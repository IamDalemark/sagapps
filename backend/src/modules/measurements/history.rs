use crate::{modules::identity::sessions::principal, platform::http::Page};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgExecutor, PgPool, types::Json as SqlJson};
use uuid::Uuid;

pub(super) async fn list(
    State(db): State<PgPool>,
    headers: HeaderMap,
    page: Page,
) -> Result<Json<Value>, StatusCode> {
    let account = principal(&db, &headers).await?.account_id;
    let cursor = page
        .cursor
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut rows = sqlx::query_as::<_, (Uuid, Value)>(
        "SELECT id,jsonb_build_object(
            'reading_id',id,'status','accepted','captured_at',captured_at,'received_at',received_at,
            'cell',cell,'carrier',carrier,'radio',payload->'radio','context',context,
            'outcome',outcome,'digest',digest,'signal_type',payload->'signal_type',
            'signal_dbm',payload->'signal_dbm','download_kbps',payload->'download_kbps',
            'upload_kbps',payload->'upload_kbps','latency_ms',payload->'latency_ms',
            'null_reason',payload->'null_reason')
         FROM readings
         WHERE account_id=$1 AND ($2::uuid IS NULL OR (received_at,id) <
            (SELECT received_at,id FROM readings WHERE id=$2 AND account_id=$1))
         ORDER BY received_at DESC,id DESC LIMIT $3",
    )
    .bind(account)
    .bind(cursor)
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
    let items: Vec<_> = rows.into_iter().map(|row| row.1).collect();
    Ok(Json(json!({"items":items,"next_cursor":next})))
}

#[derive(Debug, Deserialize)]
pub struct ProbeEvidence {
    pub id: Uuid,
    pub started_at: DateTime<Utc>,
    pub pings: Vec<DateTime<Utc>>,
    pub downloaded_at: DateTime<Utc>,
    pub download_bytes: i32,
    pub upload_started_at: DateTime<Utc>,
    pub uploaded_at: DateTime<Utc>,
    pub upload_bytes: i32,
}

#[derive(Debug, sqlx::FromRow)]
pub struct Evidence {
    pub id: Uuid,
    pub account_id: Uuid,
    pub installation_id: Uuid,
    pub captured_at: DateTime<Utc>,
    pub received_at: DateTime<Utc>,
    pub cell: String,
    pub area: String,
    pub carrier: String,
    pub context: String,
    pub band: i16,
    pub outcome: String,
    pub digest: String,
    pub consent_revision: i64,
    pub policy_version: String,
    pub payload: Value,
    pub probe: Option<SqlJson<ProbeEvidence>>,
}

/// Resolve an accepted reading for internal verification, including its server receipt.
pub async fn evidence<'e>(
    db: impl PgExecutor<'e>,
    id: Uuid,
) -> Result<Option<Evidence>, sqlx::Error> {
    sqlx::query_as(
        "SELECT r.id,r.account_id,r.installation_id,r.captured_at,r.received_at,
                r.cell,r.area,r.carrier,r.context,r.band,r.outcome,r.digest,r.payload,
                c.revision AS consent_revision,c.policy_version,
                CASE WHEN p.id IS NOT NULL THEN jsonb_build_object(
                    'id',p.id,'started_at',p.started_at,'pings',p.pings,
                    'downloaded_at',p.downloaded_at,'download_bytes',p.download_bytes,
                    'upload_started_at',p.upload_started_at,'uploaded_at',p.uploaded_at,
                    'upload_bytes',p.upload_bytes) END AS probe
         FROM readings r
         JOIN consent_revisions c ON c.account_id=r.account_id
            AND c.revision=(r.payload->>'consent_revision')::bigint
         LEFT JOIN probe_sessions p ON p.reading_id=r.id
         WHERE r.id=$1",
    )
    .bind(id)
    .fetch_optional(db)
    .await
}
