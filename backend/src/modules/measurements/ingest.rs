use super::{
    Tx,
    envelope::{Envelope, Observation},
    lock_account, probes,
};
use crate::{
    modules::identity::sessions::principal,
    platform::{
        http::Input,
        idempotency::{self, Error, Kind, Outcome, Request},
        outbox,
        policy::{keccak256, manila_band, parent_area},
    },
};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};
use sqlx::{Acquire, PgPool};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Batch {
    items: Vec<Box<RawValue>>,
}

pub(super) async fn accept(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Input(batch): Input<Batch>,
) -> Result<Json<Value>, StatusCode> {
    let owner = principal(&db, &headers).await?;
    let account = owner.account_id;
    let key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .ok_or(StatusCode::BAD_REQUEST)?;
    if !(1..=20).contains(&batch.items.len()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let body = serde_json::to_vec(&batch.items).map_err(|_| StatusCode::BAD_REQUEST)?;
    let result = idempotency::execute(
        &db,
        Request {
            caller: account,
            key,
            operation: "POST /readings",
            body: &body,
            kind: Kind::Json,
        },
        move |tx| {
            Box::pin(async move {
                if !lock_account(tx, &owner).await? {
                    return Ok(false);
                }
                sqlx::query_scalar(
                    "SELECT EXISTS(SELECT FROM pilot_enrollments WHERE account_id=$1)",
                )
                .bind(account)
                .fetch_one(&mut **tx)
                .await
                .map_err(Error::from)
            })
        },
        move |tx| {
            Box::pin(async move {
                let now = Utc::now();
                let mut results = Vec::with_capacity(batch.items.len());
                for item in batch.items {
                    results.push(receive(tx, account, now, &item).await?);
                }
                Ok(Outcome {
                    resource_id: Uuid::new_v4(),
                    response: Some(json!({"items":results})),
                })
            })
        },
    )
    .await
    .map_err(StatusCode::from)?;
    result.response.map(Json).ok_or(StatusCode::CONFLICT)
}

#[derive(sqlx::FromRow)]
struct Grant {
    public_key: Vec<u8>,
    background: bool,
    probes: bool,
}

fn rejected(payload: &Value, reason: &str) -> Value {
    match payload["reading_id"]
        .as_str()
        .and_then(|value| Uuid::parse_str(value).ok())
    {
        Some(id) => json!({"status":"rejected","reason":reason,"reading_id":id}),
        None => json!({"status":"rejected","reason":reason}),
    }
}

async fn receive(
    tx: &mut Tx,
    account: Uuid,
    now: DateTime<Utc>,
    item: &RawValue,
) -> Result<Value, Error> {
    let input: Envelope<'_> = match serde_json::from_str(item.get()) {
        Ok(value) => value,
        Err(_) => {
            let raw = serde_json::from_str::<Value>(item.get()).unwrap_or(Value::Null);
            return Ok(rejected(&raw["payload"], "invalid_shape"));
        }
    };
    let payload: Value = match serde_json::from_str(input.payload.get()) {
        Ok(value) => value,
        Err(_) => return Ok(rejected(&Value::Null, "invalid_shape")),
    };
    let reading = match Observation::parse(input.payload, &payload) {
        Ok(obs) => obs,
        Err(reason) => return Ok(rejected(&payload, reason)),
    };
    let id = reading.reading_id;
    let reject = |reason: &str| json!({"reading_id":id,"status":"rejected","reason":reason});
    let grant = sqlx::query_as::<_, Grant>(
        "SELECT i.public_key,c.background,c.probes
         FROM installations i JOIN consent_revisions c USING(account_id)
         JOIN pilot_cells p ON p.cell=$4 AND p.policy_version=c.policy_version
         WHERE i.account_id=$1 AND i.id=$2 AND c.manual AND c.revision=$3
           AND c.revision=(SELECT max(revision) FROM consent_revisions WHERE account_id=$1)",
    )
    .bind(account)
    .bind(reading.installation_id)
    .bind(reading.consent_revision)
    .bind(&reading.cell)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(grant) = grant else {
        return Ok(reject("ineligible"));
    };
    if reading.automatic && (!grant.background || (reading.probe_id.is_some() && !grant.probes)) {
        return Ok(reject("consent_required"));
    }
    let Some(der) = input.verify(&payload, &grant.public_key) else {
        return Ok(reject("invalid_signature"));
    };
    let Ok(digest) = keccak256(&payload) else {
        return Ok(reject("invalid_shape"));
    };
    let accepted = json!({"reading_id":id,"status":"accepted","digest":digest});
    let conflict = json!({"reading_id":id,"status":"conflict"});
    let previous: Option<(Uuid, String)> =
        sqlx::query_as("SELECT account_id,digest FROM readings WHERE id=$1")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await?;
    if let Some((previous_account, previous_digest)) = previous {
        return Ok(
            if previous_account == account && previous_digest == digest {
                accepted
            } else {
                conflict
            },
        );
    }
    if reading.captured_at < now - Duration::hours(48)
        || reading.captured_at > now + Duration::minutes(5)
    {
        return Ok(reject("outside_window"));
    }
    let area = reading
        .cell
        .parse()
        .ok()
        .and_then(parent_area)
        .ok_or(Error::Conflict)?;
    // Keep the unique reading and its consumed probe in one savepoint.
    let mut row = tx.begin().await?;
    let inserted = sqlx::query(
        "INSERT INTO readings(id,account_id,installation_id,captured_at,cell,area,carrier,context,band,outcome,digest,payload,signature,received_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14) ON CONFLICT(id) DO NOTHING",
    )
    .bind(id)
    .bind(account)
    .bind(reading.installation_id)
    .bind(reading.captured_at)
    .bind(&reading.cell)
    .bind(area.to_string())
    .bind(&reading.carrier)
    .bind(&reading.context)
    .bind(manila_band(reading.captured_at) as i16)
    .bind(&reading.outcome)
    .bind(&digest)
    .bind(payload)
    .bind(der)
    .bind(now)
    .execute(&mut *row)
    .await?;
    if inserted.rows_affected() == 0 {
        row.rollback().await?;
        return Ok(conflict);
    }
    if let Some(probe) = reading.probe_id {
        match probes::claim(&mut row, account, probe, &reading).await? {
            probes::Claim::Accepted => {}
            probes::Claim::Reused => {
                row.rollback().await?;
                return Ok(conflict);
            }
            probes::Claim::Invalid => {
                row.rollback().await?;
                return Ok(reject("invalid_probe"));
            }
        }
    }
    outbox::publish(
        &mut row,
        "ReadingAccepted",
        &id.to_string(),
        &json!({"version":1,"reading_id":id}),
    )
    .await?;
    row.commit().await?;
    Ok(accepted)
}
