use super::Evidence;
use sqlx::PgExecutor;
use uuid::Uuid;

#[derive(sqlx::FromRow)]
pub(crate) struct Candidate {
    pub id: Uuid,
    pub signal_type: Option<String>,
    pub signal_dbm: Option<String>,
}

pub(crate) async fn peers<'e>(
    db: impl PgExecutor<'e>,
    reading: &Evidence,
) -> Result<Vec<Candidate>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id,payload->>'signal_type' AS signal_type,payload->>'signal_dbm' AS signal_dbm
         FROM readings
         WHERE cell=$1 AND carrier=$2 AND context=$3 AND band=$4 AND outcome=$5
           AND captured_at BETWEEN $6::timestamptz-interval '24 hours'
                               AND $6::timestamptz+interval '24 hours'
           AND account_id<>$7 AND installation_id<>$8",
    )
    .bind(&reading.cell)
    .bind(&reading.carrier)
    .bind(&reading.context)
    .bind(reading.band)
    .bind(&reading.outcome)
    .bind(reading.captured_at)
    .bind(reading.account_id)
    .bind(reading.installation_id)
    .fetch_all(db)
    .await
}
