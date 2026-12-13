use super::{Tx, envelope::Observation, lock_account};
use crate::{
    modules::identity::sessions::{Principal, principal},
    platform::{
        http::Input,
        idempotency::{self, Error, Kind, Outcome, Request},
    },
};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
};
use rand::{RngCore, rngs::OsRng};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use std::time::{Duration, Instant};
use uuid::Uuid;

const DOWNLOAD: usize = 512 * 1024;
const UPLOAD: usize = 128 * 1024;
// Include bounded control bodies. Even abandoned probes reserve a full transfer.
const DAILY_SESSIONS: i64 = (5 * 1024 * 1024 / (DOWNLOAD + UPLOAD + 2048)) as i64;

pub(super) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/probes", post(start).layer(DefaultBodyLimit::max(1024)))
        .route("/probes/{id}/ping", get(ping).head(reject_head))
        .route("/probes/{id}/download", get(download).head(reject_head))
        .route("/probes/{id}/upload", post(upload))
        .layer(middleware::from_fn(no_store))
}

async fn reject_head() -> StatusCode {
    StatusCode::METHOD_NOT_ALLOWED
}

async fn no_store(request: axum::extract::Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("private, no-store, no-transform"),
    );
    response
}

fn internal<E>(_: E) -> StatusCode {
    StatusCode::INTERNAL_SERVER_ERROR
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Device {
    installation_id: Uuid,
    consent_revision: i64,
    automatic: bool,
}

impl Device {
    async fn eligible(self, tx: &mut Tx, account: Uuid) -> Result<bool, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT FROM installations i JOIN pilot_enrollments p USING(account_id)
                JOIN consent_revisions c USING(account_id)
                WHERE i.account_id=$1 AND i.id=$2 AND c.revision=$3 AND c.manual
                  AND (NOT $4 OR (c.background AND c.probes))
                  AND c.revision=(SELECT max(revision) FROM consent_revisions WHERE account_id=$1)
            )",
        )
        .bind(account)
        .bind(self.installation_id)
        .bind(self.consent_revision)
        .bind(self.automatic)
        .fetch_one(&mut **tx)
        .await
    }
}

fn key(headers: &HeaderMap) -> Result<&str, StatusCode> {
    headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_graphic()))
        .ok_or(StatusCode::BAD_REQUEST)
}

async fn start(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Input(device): Input<Device>,
) -> Result<Json<Value>, StatusCode> {
    let owner = principal(&db, &headers).await?;
    let account = owner.account_id;
    let body = serde_json::to_vec(&device).map_err(internal)?;
    let request = Request {
        caller: account,
        key: key(&headers)?,
        operation: "POST /probes",
        body: &body,
        kind: Kind::Credentials,
    };
    let result=idempotency::execute(&db,request,
        move |tx|Box::pin(async move {
            Ok(lock_account(tx, &owner).await? && device.eligible(tx, account).await?)
        }),
        move |tx|Box::pin(async move {
            // The two-hour spacing also applies across a Manila midnight.
            let id=sqlx::query_scalar(
                "INSERT INTO probe_sessions(id,account_id,installation_id,consent_revision,automatic)
                 SELECT $1,$2,$3,$4,$5 FROM probe_sessions
                 WHERE installation_id=$3 AND started_at >=
                    LEAST(date_trunc('day',now(),'Asia/Manila'),now()-interval '2 hours')
                 HAVING count(*) FILTER (WHERE started_at>=date_trunc('day',now(),'Asia/Manila'))<$6
                    AND (NOT $5 OR (
                        count(*) FILTER (WHERE automatic AND started_at>=date_trunc('day',now(),'Asia/Manila'))<4
                        AND count(*) FILTER (WHERE automatic AND started_at>now()-interval '2 hours')=0))
                 RETURNING id",
            )
            .bind(Uuid::new_v4()).bind(account).bind(device.installation_id)
            .bind(device.consent_revision).bind(device.automatic).bind(DAILY_SESSIONS)
            .fetch_one(&mut **tx).await?;
            Ok(Outcome{resource_id:id,response:None})
        }),
    ).await.map_err(|error|match error {
        Error::Database(sqlx::Error::RowNotFound)=>StatusCode::TOO_MANY_REQUESTS,
        _=>StatusCode::from(error),
    })?;
    Ok(Json(json!({"probe_id":result.resource_id})))
}

async fn authorize(db: &PgPool, owner: &Principal, id: Uuid) -> Result<Tx, StatusCode> {
    let mut tx = db.begin().await.map_err(internal)?;
    if !lock_account(&mut tx, owner).await.map_err(internal)? {
        return Err(StatusCode::FORBIDDEN);
    }
    let valid: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT FROM probe_sessions s
            JOIN pilot_enrollments p USING(account_id)
            JOIN consent_revisions c ON c.account_id=s.account_id AND c.revision=s.consent_revision
            WHERE s.id=$1 AND s.account_id=$2 AND c.manual
              AND (NOT s.automatic OR (c.background AND c.probes))
              AND c.revision=(SELECT max(revision) FROM consent_revisions WHERE account_id=$2)
        )",
    )
    .bind(id)
    .bind(owner.account_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(internal)?;
    if !valid {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(tx)
}

async fn ping(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, StatusCode> {
    let owner = principal(&db, &headers).await?;
    let mut tx = authorize(&db, &owner, id).await?;
    let result = sqlx::query(
        "UPDATE probe_sessions SET pings=array_append(pings,clock_timestamp())
         WHERE id=$1 AND cardinality(pings)<3
           AND started_at>clock_timestamp()-interval '15 seconds'",
    )
    .bind(id)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    if result.rows_affected() == 0 {
        return Err(StatusCode::CONFLICT);
    }
    tx.commit().await.map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

fn payload() -> Result<Vec<u8>, rand::Error> {
    let mut bytes = vec![0; DOWNLOAD];
    OsRng.try_fill_bytes(&mut bytes)?;
    Ok(bytes)
}

async fn download(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Vec<u8>, StatusCode> {
    let owner = principal(&db, &headers).await?;
    let mut tx = authorize(&db, &owner, id).await?;
    let result = sqlx::query(
        "UPDATE probe_sessions SET downloaded_at=clock_timestamp(),download_bytes=$2
         WHERE id=$1 AND cardinality(pings)=3 AND downloaded_at IS NULL
           AND started_at>clock_timestamp()-interval '15 seconds'",
    )
    .bind(id)
    .bind(DOWNLOAD as i32)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    if result.rows_affected() == 0 {
        return Err(StatusCode::CONFLICT);
    }
    let bytes = payload().map_err(internal)?;
    tx.commit().await.map_err(internal)?;
    Ok(bytes)
}

async fn upload(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    body: Body,
) -> Result<Json<Value>, StatusCode> {
    let owner = principal(&db, &headers).await?;
    key(&headers)?;
    let mut tx = authorize(&db, &owner, id).await?;
    // Reserve the upload before reading a single byte. Never hold a SQL
    // transaction over the network. An interrupted upload stays charged.
    let remaining: i64=sqlx::query_scalar(
        "UPDATE probe_sessions SET upload_started_at=clock_timestamp()
         WHERE id=$1 AND downloaded_at IS NOT NULL AND upload_started_at IS NULL
           AND started_at>clock_timestamp()-interval '15 seconds'
         RETURNING floor(extract(epoch FROM started_at+interval '15 seconds'-clock_timestamp())*1000)::bigint",
    )
    .bind(id).fetch_optional(&mut *tx).await.map_err(internal)?.ok_or(StatusCode::CONFLICT)?;
    tx.commit().await.map_err(internal)?;
    let bytes = tokio::time::timeout(
        Duration::from_millis(remaining.max(0) as u64),
        to_bytes(body, UPLOAD),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    if bytes.len() != UPLOAD {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut tx = authorize(&db, &owner, id).await?;
    let result = sqlx::query(
        "UPDATE probe_sessions SET uploaded_at=clock_timestamp(),upload_bytes=$2
         WHERE id=$1 AND uploaded_at IS NULL
           AND started_at>clock_timestamp()-interval '15 seconds'",
    )
    .bind(id)
    .bind(UPLOAD as i32)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    if result.rows_affected() == 0 {
        return Err(StatusCode::CONFLICT);
    }
    tx.commit().await.map_err(internal)?;
    Ok(Json(json!({"received_bytes":UPLOAD})))
}

#[derive(PartialEq, Eq)]
pub(super) enum Claim {
    Accepted,
    Reused,
    Invalid,
}

/// Claim the completed run in the same transaction as reading acceptance.
/// Compare its timing to capture so the same rules apply to offline sync.
pub(super) async fn claim(
    tx: &mut Transaction<'_, Postgres>,
    account: Uuid,
    probe_id: Uuid,
    reading: &Observation,
) -> Result<Claim, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE probe_sessions SET reading_id=$4
         WHERE id=$1 AND account_id=$2 AND installation_id=$3
           AND reading_id IS NULL AND consent_revision=$6 AND automatic=$7
           AND cardinality(pings)=3 AND download_bytes=524288 AND upload_bytes=131072
           AND started_at<=pings[1] AND pings[1]<=pings[2] AND pings[2]<=pings[3]
           AND pings[3]<=downloaded_at AND downloaded_at<=upload_started_at
           AND upload_started_at<=uploaded_at AND uploaded_at<started_at+interval '15 seconds'
           AND $5 BETWEEN started_at-interval '15 seconds' AND uploaded_at+interval '15 seconds'",
    )
    .bind(probe_id)
    .bind(account)
    .bind(reading.installation_id)
    .bind(reading.reading_id)
    .bind(reading.captured_at)
    .bind(reading.consent_revision)
    .bind(reading.automatic)
    .execute(&mut **tx)
    .await?;
    if result.rows_affected() == 1 {
        return Ok(Claim::Accepted);
    }
    let reused: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM probe_sessions
         WHERE id=$1 AND account_id=$2 AND installation_id=$3 AND reading_id IS NOT NULL)",
    )
    .bind(probe_id)
    .bind(account)
    .bind(reading.installation_id)
    .fetch_one(&mut **tx)
    .await?;
    Ok(if reused {
        Claim::Reused
    } else {
        Claim::Invalid
    })
}

/// Independent local readiness sample. Missing samples also indicate a gap in
/// monitoring. This measures the server, never the participant's mobile route.
pub async fn sample_health(db: &PgPool) -> Result<(), sqlx::Error> {
    let start = Instant::now();
    let healthy = tokio::time::timeout(Duration::from_secs(15), async {
        sqlx::query("SELECT id FROM probe_sessions LIMIT 0")
            .execute(db)
            .await
            .is_ok()
            && payload().is_ok()
    })
    .await
    .unwrap_or(false);
    sqlx::query("INSERT INTO probe_health(elapsed_ms,healthy) VALUES ($1,$2)")
        .bind(start.elapsed().as_millis() as i64)
        .bind(healthy)
        .execute(db)
        .await?;
    Ok(())
}
