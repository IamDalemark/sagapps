use crate::{
    modules::measurements::Evidence,
    platform::{outbox, policy::manila_week},
};
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::json;
use sqlx::{PgExecutor, Postgres, Transaction};
use uuid::Uuid;

// Proof leaves use bits 0 through 4 in this order.
const SERVICE: i16 = 1;
const DOWNLOAD: i16 = 2;
const UPLOAD: i16 = 4;
const LATENCY: i16 = 8;
const SIGNAL: i16 = 16;

pub(super) fn eligible_fields(mask: i16) -> Vec<&'static str> {
    [
        (SERVICE, "service_available"),
        (DOWNLOAD, "download_kbps"),
        (UPLOAD, "upload_kbps"),
        (LATENCY, "latency_ms"),
        (SIGNAL, "signal_dbm"),
    ]
    .into_iter()
    .filter_map(|(bit, name)| (mask & bit != 0).then_some(name))
    .collect()
}

#[derive(Debug, sqlx::FromRow)]
pub struct VerifiedFact {
    pub reading_id: Uuid,
    pub evidence_handle: Uuid,
    pub account_id: Uuid,
    pub digest: String,
    pub captured_at: DateTime<Utc>,
    pub decided_at: DateTime<Utc>,
    pub area: String,
    pub week: NaiveDate,
    pub cell: String,
    pub carrier: String,
    pub band: i16,
    pub context: String,
    pub consent_revision: i64,
    pub policy_version: String,
    pub field_mask: i16,
    pub service_available: Option<bool>,
    pub download_kbps: Option<i64>,
    pub upload_kbps: Option<i64>,
    pub latency_ms: Option<i32>,
    pub signal_type: Option<String>,
    pub signal_dbm: Option<i16>,
}

/// Resolve a finalized private fact by reading ID.
pub async fn verified_fact<'e>(
    db: impl PgExecutor<'e>,
    id: Uuid,
) -> Result<Option<VerifiedFact>, sqlx::Error> {
    sqlx::query_as("SELECT * FROM verified_facts WHERE reading_id=$1")
        .bind(id)
        .fetch_optional(db)
        .await
}

/// List only finalized private inputs for a Manila capture week.
pub async fn verified_for_area_week<'e>(
    db: impl PgExecutor<'e>,
    area: &str,
    week: NaiveDate,
) -> Result<Vec<VerifiedFact>, sqlx::Error> {
    sqlx::query_as(
        "SELECT * FROM verified_facts WHERE area=$1 AND week=$2 ORDER BY captured_at,reading_id",
    )
    .bind(area)
    .bind(week)
    .fetch_all(db)
    .await
}

pub(super) fn mask(outcome: &str, fields: &[&str]) -> i16 {
    let mut mask = 0;
    if matches!(outcome, "no_service" | "measured") {
        mask |= SERVICE;
    }
    for (name, flag) in [
        ("download_kbps", DOWNLOAD),
        ("upload_kbps", UPLOAD),
        ("latency_ms", LATENCY),
        ("signal_dbm", SIGNAL),
    ] {
        if fields.contains(&name) {
            mask |= flag;
        }
    }
    mask
}

pub(super) async fn freeze(
    tx: &mut Transaction<'_, Postgres>,
    reading: &Evidence,
    mask: i16,
    decided_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let updated = sqlx::query(
        "WITH changed AS (
            UPDATE decisions SET state='verified',reason='independent_corroboration',
                revision=revision+1,decided_at=$2
            WHERE reading_id=$1 AND state='pending' AND deadline>$2
            RETURNING reading_id,revision,state,reason,decided_at
         )
         INSERT INTO decision_history(reading_id,revision,state,reason,decided_at)
         SELECT reading_id,revision,state,reason,decided_at FROM changed",
    )
    .bind(reading.id)
    .bind(decided_at)
    .execute(&mut **tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Ok(());
    }
    let value = |field, bit| {
        (mask & bit != 0)
            .then(|| reading.payload[field].as_i64())
            .flatten()
    };
    let signal_type = (mask & SIGNAL != 0)
        .then(|| reading.payload["signal_type"].as_str())
        .flatten();
    sqlx::query(
        "INSERT INTO verified_facts(reading_id,evidence_handle,account_id,digest,captured_at,decided_at,
            area,week,cell,carrier,band,context,consent_revision,policy_version,field_mask,service_available,
            download_kbps,upload_kbps,latency_ms,signal_type,signal_dbm)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21)",
    )
    .bind(reading.id)
    .bind(Uuid::new_v4())
    .bind(reading.account_id)
    .bind(&reading.digest)
    .bind(reading.captured_at)
    .bind(decided_at)
    .bind(&reading.area)
    .bind(manila_week(reading.captured_at))
    .bind(&reading.cell)
    .bind(&reading.carrier)
    .bind(reading.band)
    .bind(&reading.context)
    .bind(reading.consent_revision)
    .bind(&reading.policy_version)
    .bind(mask)
    .bind((mask & SERVICE != 0).then_some(reading.outcome == "measured"))
    .bind(value("download_kbps", DOWNLOAD))
    .bind(value("upload_kbps", UPLOAD))
    .bind(value("latency_ms", LATENCY).and_then(|value| i32::try_from(value).ok()))
    .bind(signal_type)
    .bind(value("signal_dbm", SIGNAL).and_then(|value| i16::try_from(value).ok()))
    .execute(&mut **tx).await?;
    outbox::publish(
        tx,
        "ReadingVerified",
        &reading.id.to_string(),
        &json!({"version":1,"reading_id":reading.id}),
    )
    .await?;
    Ok(())
}
