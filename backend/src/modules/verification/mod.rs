mod expiry;
mod facts;
mod matching;
mod owner;
mod review;
mod screen;

pub use expiry::expire_due;
pub use facts::{VerifiedFact, verified_fact, verified_for_area_week};
pub use review::area_week_on_hold;

use crate::{
    modules::measurements::evidence,
    platform::{
        outbox,
        policy::{Clock, SystemClock},
    },
};
use chrono::Duration;
use serde::Deserialize;
use sqlx::{PgPool, Postgres, Transaction};
use std::time::Duration as Wait;
use uuid::Uuid;

const CONSUMER: &str = "verification";
const TOPIC: &str = "ReadingAccepted";

pub fn routes() -> axum::Router<PgPool> {
    review::routes().merge(owner::routes())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Accepted {
    version: u8,
    reading_id: Uuid,
}

/// Returns true after claiming a delivery, including one whose reading was erased.
pub async fn process_next(db: &PgPool, clock: &dyn Clock) -> Result<bool, sqlx::Error> {
    let Some(lease) = outbox::lease(db, TOPIC, CONSUMER).await? else {
        return Ok(false);
    };
    if let Err(error) = apply(db, clock, &lease).await {
        outbox::fail(db, &lease).await?;
        return Err(error);
    }
    Ok(true)
}

async fn apply(db: &PgPool, clock: &dyn Clock, lease: &outbox::Lease) -> Result<(), sqlx::Error> {
    let Some(mut tx) = outbox::begin_effect(db, lease).await? else {
        return Ok(());
    };
    if let Err(error) = consume(&mut tx, clock, lease).await {
        tx.rollback().await?;
        return Err(error);
    }
    tx.commit().await
}

async fn consume(
    tx: &mut Transaction<'_, Postgres>,
    clock: &dyn Clock,
    lease: &outbox::Lease,
) -> Result<(), sqlx::Error> {
    let accepted: Accepted = serde_json::from_value(lease.payload.clone())
        .map_err(|_| sqlx::Error::Protocol("invalid ReadingAccepted event".into()))?;
    if accepted.version != 1 || lease.business_key != accepted.reading_id.to_string() {
        return Err(sqlx::Error::Protocol(
            "invalid ReadingAccepted version or key".into(),
        ));
    }
    let Some(observation) = evidence(&mut **tx, accepted.reading_id).await? else {
        return Ok(());
    };
    matching::lock(tx, &observation).await?;
    let screened = screen::screen(&observation);
    let deadline = observation.captured_at + Duration::hours(72);
    let now = clock.now();
    let appended = sqlx::query(
        "WITH inserted AS (
            INSERT INTO decisions(reading_id,state,reason,deadline,revision,decided_at)
            VALUES ($1,$2,$3,$4,1,$5)
            ON CONFLICT(reading_id) DO NOTHING
            RETURNING reading_id,revision,state,reason,decided_at
         )
         INSERT INTO decision_history(reading_id,revision,state,reason,decided_at)
         SELECT reading_id,revision,state,reason,decided_at FROM inserted",
    )
    .bind(observation.id)
    .bind(screened.state)
    .bind(screened.reason)
    .bind(deadline)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    if screened.state == "pending" && deadline > now {
        let pending = appended.rows_affected() == 1
            || sqlx::query_scalar::<_, bool>(
                "SELECT state='pending' FROM decisions WHERE reading_id=$1",
            )
            .bind(observation.id)
            .fetch_one(&mut **tx)
            .await?;
        if pending {
            matching::record(tx, &observation, now).await?;
        }
    }
    Ok(())
}

pub async fn run(db: PgPool) {
    loop {
        match process_next(&db, &SystemClock).await {
            Ok(true) => continue,
            Ok(false) => {}
            Err(_) => eprintln!("verification delivery failed"),
        }
        tokio::time::sleep(Wait::from_secs(1)).await;
    }
}

/// Pilot-wide decision index. No geography or contributor identity is needed for scheduling.
#[derive(sqlx::FromRow)]
pub(crate) struct ProofCandidate {
    pub reading_id: Uuid,
    pub evidence_handle: Uuid,
    pub decided_at: chrono::DateTime<chrono::Utc>,
}

pub(crate) async fn proof_candidates(
    tx: &mut Transaction<'_, Postgres>,
    captured_after: chrono::DateTime<chrono::Utc>,
    captured_through: chrono::DateTime<chrono::Utc>,
    decided_before: chrono::DateTime<chrono::Utc>,
) -> Result<Vec<ProofCandidate>, sqlx::Error> {
    sqlx::query_as(
        "SELECT reading_id,evidence_handle,decided_at FROM verified_facts
        WHERE captured_at>$1 AND captured_at<=$2 AND decided_at<$3
        ORDER BY decided_at,reading_id",
    )
    .bind(captured_after)
    .bind(captured_through)
    .bind(decided_before)
    .fetch_all(&mut **tx)
    .await
}

/// Keep the document for each finalized policy version stable for receipt verification.
pub(crate) fn proof_policy(version: &str) -> Option<serde_json::Value> {
    match version {
        "pilot-v1" => Some(serde_json::json!({
            "version":"pilot-v1",
            "max_arrival_hours":48,
            "max_clock_lead_minutes":5,
            "decision_deadline_hours":72,
            "peer_window_hours":24,
            "distinct":["account","installation"],
            "match":["cell","carrier","context","band","modality"],
            "signal":{"same_type":true,"max_difference_db":15},
            "active":{"pings":3,"download_bytes":524288,"upload_bytes":131072,
                      "duration_under_seconds":15,"healthy_endpoint":true}
        })),
        _ => None,
    }
}
