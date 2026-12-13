use super::comparison::{
    METHODOLOGY_VERSION, ReleaseInfo, ReportMetric, ReportParams, ReportPayload, build_report,
};
use crate::{
    modules::{
        coverage::release::{manifest, released_area},
        identity::{roles, sessions::principal},
    },
    platform::{
        http::{Input, Page},
        idempotency::{self, Error, Kind, Outcome, Request},
        policy::{Clock, keccak256, manila_week},
    },
};
use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction, types::Json as SqlJson};
use std::sync::Arc;
use uuid::Uuid;

type Tx = Transaction<'static, Postgres>;
type Time = Arc<dyn Clock>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CreateReportRequest {
    area: String,
    week: NaiveDate,
    carriers: Option<Vec<String>>,
    band: Option<i16>,
    context: Option<String>,
    metric: Option<ReportMetric>,
}

#[derive(sqlx::FromRow)]
pub(super) struct StoredRun {
    pub id: Uuid,
    pub owner_id: Uuid,
    pub grant_id: Uuid,
    pub area: String,
    pub week: NaiveDate,
    pub release_id: Uuid,
    pub methodology_version: i32,
    pub digest: String,
    pub status: String,
    pub snapshot: SqlJson<ReportPayload>,
    pub created_at: DateTime<Utc>,
}

pub fn private_no_store_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    headers
}

pub async fn purge_expired(db: &PgPool, now: DateTime<Utc>) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query(
        "DELETE FROM report_runs r
         USING entitlements g
         WHERE r.grant_id = g.id AND g.expires_at <= $1",
    )
    .bind(now)
    .execute(db)
    .await?
    .rows_affected())
}

async fn authorize_buyer(db: &PgPool, headers: &HeaderMap) -> Result<Uuid, StatusCode> {
    let account = principal(db, headers).await?.account_id;
    roles::require(db, account, "buyer").await?;
    Ok(account)
}

async fn active_grant_tx(
    tx: &mut Tx,
    buyer: Uuid,
    area: &str,
    week: NaiveDate,
    now: DateTime<Utc>,
) -> Result<Option<Uuid>, sqlx::Error> {
    if week >= manila_week(now) {
        return Ok(None);
    }
    sqlx::query_scalar(
        "SELECT g.id FROM entitlements g
         JOIN orders o ON o.id=g.order_id
         JOIN role_grants r ON r.account_id=o.buyer_id AND r.role='buyer'
         JOIN sales_catalog c ON c.area=o.area AND c.week=$3 AND c.released_at<=$4
         WHERE o.buyer_id=$1 AND o.area=$2 AND (o.sku='area-pass' OR o.week=$3)
           AND g.starts_at<=$4 AND g.expires_at>$4 AND g.revoked_at IS NULL
         ORDER BY g.expires_at DESC, g.id LIMIT 1",
    )
    .bind(buyer)
    .bind(area)
    .bind(week)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await
}

fn run_json(run: &StoredRun) -> Value {
    json!({
        "id": run.id,
        "grant_id": run.grant_id,
        "area": run.area,
        "week": run.week,
        "release_id": run.release_id,
        "methodology_version": run.methodology_version,
        "digest": run.digest,
        "status": run.status,
        "created_at": run.created_at,
        "report": run.snapshot.0,
    })
}

pub(super) async fn load_authorized_run(
    db: &PgPool,
    caller: Uuid,
    run_id: Uuid,
    now: DateTime<Utc>,
) -> Result<StoredRun, StatusCode> {
    let Some(run) = sqlx::query_as::<_, StoredRun>(
        "SELECT id, owner_id, grant_id, area, week, release_id,
                methodology_version, digest, status, snapshot, created_at
         FROM report_runs WHERE id=$1",
    )
    .bind(run_id)
    .fetch_optional(db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    else {
        return Err(StatusCode::NOT_FOUND);
    };

    if run.owner_id != caller {
        return Err(StatusCode::NOT_FOUND);
    }

    let quarantined: Option<bool> =
        sqlx::query_scalar("SELECT quarantined FROM coverage_releases WHERE id=$1")
            .bind(run.release_id)
            .fetch_optional(db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if quarantined != Some(false) {
        return Err(StatusCode::CONFLICT);
    }

    if run.week >= manila_week(now) {
        return Err(StatusCode::FORBIDDEN);
    }

    let grant_state = sqlx::query_as::<_, (DateTime<Utc>, Option<DateTime<Utc>>, bool)>(
        "SELECT g.expires_at, g.revoked_at,
                EXISTS(SELECT FROM sales_catalog c
                       WHERE c.area=o.area AND c.week=$3 AND c.released_at<=$5)
         FROM entitlements g
         JOIN orders o ON o.id=g.order_id
         WHERE g.id=$1 AND o.buyer_id=$2 AND o.area=$4
           AND (o.sku='area-pass' OR o.week=$3)
           AND g.starts_at<=$5",
    )
    .bind(run.grant_id)
    .bind(caller)
    .bind(run.week)
    .bind(&run.area)
    .bind(now)
    .fetch_optional(db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let Some((expires_at, revoked_at, catalog_ok)) = grant_state else {
        return Err(StatusCode::FORBIDDEN);
    };
    if revoked_at.is_some() || !catalog_ok {
        return Err(StatusCode::FORBIDDEN);
    }
    if expires_at <= now {
        let _ = sqlx::query("DELETE FROM report_runs WHERE id=$1")
            .bind(run.id)
            .execute(db)
            .await;
        return Err(StatusCode::FORBIDDEN);
    }

    Ok(run)
}

pub(super) async fn create(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    headers: HeaderMap,
    Input(body): Input<CreateReportRequest>,
) -> Response {
    let caller = match authorize_buyer(&db, &headers).await {
        Ok(id) => id,
        Err(status) => return status.into_response(),
    };
    let params = match ReportParams::new(
        body.area,
        body.week,
        body.carriers,
        body.band,
        body.context,
        body.metric,
    ) {
        Ok(p) => p,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let Some(key) = headers.get("idempotency-key").and_then(|v| v.to_str().ok()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(canonical_body) = serde_json::to_vec(&params) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(params_digest) = keccak256(&json!(params)) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let now = clock.now();
    let req = Request {
        caller,
        key,
        operation: "POST /v1/reports",
        body: &canonical_body,
        kind: Kind::Export,
    };

    let result = idempotency::execute(
        &db,
        req,
        move |tx| {
            Box::pin(async move {
                let found = sqlx::query_scalar::<_, Uuid>(
                    "SELECT account_id FROM role_grants WHERE account_id=$1 AND role='buyer' FOR UPDATE",
                )
                .bind(caller)
                .fetch_optional(&mut **tx)
                .await?;
                Ok(found.is_some())
            })
        },
        move |tx| {
            Box::pin(async move {
                let Some(grant_id) =
                    active_grant_tx(tx, caller, &params.area, params.week, now).await?
                else {
                    return Err(Error::Forbidden);
                };
                let Some(rel_manifest) = manifest(tx, params.week).await? else {
                    return Err(Error::Conflict);
                };
                let Some(area_cov) = released_area(tx, params.week, &params.area).await? else {
                    return Err(Error::Conflict);
                };
                let report = build_report(ReleaseInfo::from(&rel_manifest), &area_cov, params.clone());
                let run_id = Uuid::new_v4();
                let stored = sqlx::query_as::<_, StoredRun>(
                    "INSERT INTO report_runs (
                        id, owner_id, grant_id, area, week, params, params_digest,
                        release_id, methodology_version, digest, status, snapshot, created_at
                     ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'ready',$11,$12)
                     ON CONFLICT (owner_id, release_id, params_digest) DO UPDATE
                     SET grant_id = EXCLUDED.grant_id, status = 'ready'
                     RETURNING id, owner_id, grant_id, area, week, release_id,
                               methodology_version, digest, status, snapshot, created_at",
                )
                .bind(run_id)
                .bind(caller)
                .bind(grant_id)
                .bind(&params.area)
                .bind(params.week)
                .bind(SqlJson(&params))
                .bind(&params_digest)
                .bind(rel_manifest.id)
                .bind(METHODOLOGY_VERSION)
                .bind(&report.report_digest)
                .bind(SqlJson(&report))
                .bind(now)
                .fetch_one(&mut **tx)
                .await?;
                Ok(Outcome {
                    resource_id: stored.id,
                    response: Some(run_json(&stored)),
                })
            })
        },
    )
    .await;

    match result {
        Ok(Outcome {
            resource_id: _,
            response: Some(data),
        }) => (StatusCode::CREATED, private_no_store_headers(), Json(data)).into_response(),
        Ok(Outcome {
            resource_id,
            response: None,
        }) => match load_authorized_run(&db, caller, resource_id, clock.now()).await {
            Ok(run) => (
                StatusCode::OK,
                private_no_store_headers(),
                Json(run_json(&run)),
            )
                .into_response(),
            Err(status) => status.into_response(),
        },
        Err(err) => err.into_response(),
    }
}

pub(super) async fn get(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Response {
    let caller = match authorize_buyer(&db, &headers).await {
        Ok(account) => account,
        Err(status) => return status.into_response(),
    };
    match load_authorized_run(&db, caller, id, clock.now()).await {
        Ok(run) => (
            StatusCode::OK,
            private_no_store_headers(),
            Json(run_json(&run)),
        )
            .into_response(),
        Err(status) => status.into_response(),
    }
}

pub(super) async fn list(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    headers: HeaderMap,
    page: Page,
) -> Result<(HeaderMap, Json<Value>), StatusCode> {
    let caller = authorize_buyer(&db, &headers).await?;
    let cursor = page
        .cursor
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let now = clock.now();
    let _ = purge_expired(&db, now).await;

    let mut rows = sqlx::query_as::<_, (Uuid, Value)>(
        "SELECT r.id, jsonb_build_object(
            'id', r.id,
            'grant_id', r.grant_id,
            'area', r.area,
            'week', r.week,
            'release_id', r.release_id,
            'methodology_version', r.methodology_version,
            'digest', r.digest,
            'status', r.status,
            'params', r.params,
            'created_at', r.created_at
         )
         FROM report_runs r
         JOIN entitlements g ON g.id = r.grant_id
         JOIN orders o ON o.id = g.order_id
         JOIN coverage_releases cr ON cr.id = r.release_id
         WHERE r.owner_id = $1
           AND o.buyer_id = $1
           AND o.area = r.area
           AND (o.sku = 'area-pass' OR o.week = r.week)
           AND g.starts_at <= $3
           AND g.expires_at > $3
           AND g.revoked_at IS NULL
           AND NOT cr.quarantined
           AND r.week < $4
           AND ($2::uuid IS NULL OR (r.created_at, r.id) <
                (SELECT created_at, id FROM report_runs WHERE id = $2 AND owner_id = $1))
         ORDER BY r.created_at DESC, r.id DESC
         LIMIT $5",
    )
    .bind(caller)
    .bind(cursor)
    .bind(now)
    .bind(manila_week(now))
    .bind(i64::from(page.limit) + 1)
    .fetch_all(&db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let limit = usize::from(page.limit);
    let next = if rows.len() > limit {
        rows.truncate(limit);
        rows.last().map(|row| row.0)
    } else {
        None
    };
    let runs: Vec<_> = rows.into_iter().map(|row| row.1).collect();
    Ok((
        private_no_store_headers(),
        Json(json!({"runs": runs, "next_cursor": next})),
    ))
}
