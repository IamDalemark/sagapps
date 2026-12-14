use super::ledger;
use chrono::{DateTime, Utc};
use sqlx::{Error, Postgres, Transaction};
use uuid::Uuid;

pub async fn expire_due(
    tx: &mut Transaction<'_, Postgres>,
    now: DateTime<Utc>,
) -> Result<(), Error> {
    let due: Vec<Uuid> = sqlx::query_scalar(
        "SELECT c.id FROM reward_credits c JOIN reward_states s USING(id)
         WHERE c.wallet_deadline <= $1 AND s.status IN ('payable','awaiting_funding')
         ORDER BY c.id LIMIT 500 FOR UPDATE OF c SKIP LOCKED",
    )
    .bind(now)
    .fetch_all(&mut **tx)
    .await?;
    for id in due {
        let original: Option<Uuid> = sqlx::query_scalar(
            "SELECT coalesce(funding_entry,obligation_entry) FROM reward_states
             WHERE id=$1 AND wallet_deadline <= $2 AND status IN ('payable','awaiting_funding')",
        )
        .bind(id)
        .bind(now)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(entry) = original {
            ledger::correct(
                tx,
                entry,
                &format!("expiry/{id}"),
                "wallet_deadline_expired",
            )
            .await?;
        }
    }
    Ok(())
}
