use serde_json::Value;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

type Result<T> = std::result::Result<T, sqlx::Error>;

/// Append only minimal, versioned facts in the producer's transaction.
/// Reusing the business key with a different payload fails closed.
pub async fn publish(
    tx: &mut Transaction<'_, Postgres>,
    topic: &str,
    business_key: &str,
    payload: &Value,
) -> Result<Uuid> {
    sqlx::query_scalar(
        "INSERT INTO outbox_events (id,topic,business_key,payload)
         VALUES ($1,$2,$3,$4)
         ON CONFLICT (topic,business_key) DO UPDATE SET business_key=EXCLUDED.business_key
         WHERE outbox_events.payload=EXCLUDED.payload
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(topic)
    .bind(business_key)
    .bind(payload)
    .fetch_one(&mut **tx)
    .await
}

#[derive(sqlx::FromRow)]
pub struct Lease {
    pub event_id: Uuid,
    pub business_key: String,
    pub payload: Value,
    consumer: String,
    lease_id: Uuid,
}

/// Lease for one minute. A crashed worker leaves no process-local state to recover.
pub async fn lease(pool: &PgPool, topic: &str, consumer: &str) -> Result<Option<Lease>> {
    sqlx::query_as(
        "WITH candidate AS (
             SELECT e.id, e.business_key, e.payload
             FROM outbox_events e LEFT JOIN outbox_deliveries d
               ON d.event_id=e.id AND d.consumer=$2
             WHERE e.topic=$1 AND (d.event_id IS NULL OR
                 (d.completed_at IS NULL AND d.failures<5 AND d.available_at<=now()))
             ORDER BY e.created_at,e.id
             LIMIT 1 FOR UPDATE OF e SKIP LOCKED
         ), claimed AS (
             INSERT INTO outbox_deliveries AS d (event_id,consumer,lease_id,available_at)
             SELECT id,$2,$3,clock_timestamp()+interval '1 minute' FROM candidate
             ON CONFLICT (event_id,consumer) DO UPDATE
             SET lease_id=EXCLUDED.lease_id, available_at=EXCLUDED.available_at
             WHERE d.completed_at IS NULL AND d.failures<5 AND d.available_at<=now()
             RETURNING event_id,consumer,lease_id
         )
         SELECT event_id,consumer,lease_id,business_key,payload
         FROM claimed JOIN candidate ON candidate.id=claimed.event_id",
    )
    .bind(topic)
    .bind(consumer)
    .bind(Uuid::new_v4())
    .fetch_optional(pool)
    .await
}

/// Commit the returned transaction only after applying the consumer's local
/// changes. A rollback also rolls back the checkpoint. Never perform RPC in it.
pub async fn begin_effect(
    pool: &PgPool,
    lease: &Lease,
) -> Result<Option<Transaction<'static, Postgres>>> {
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        "UPDATE outbox_deliveries SET completed_at=clock_timestamp(), lease_id=NULL
         WHERE event_id=$1 AND consumer=$2 AND lease_id=$3 AND available_at>clock_timestamp()",
    )
    .bind(lease.event_id)
    .bind(&lease.consumer)
    .bind(lease.lease_id)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() == 0 {
        tx.rollback().await?;
        return Ok(None);
    }
    Ok(Some(tx))
}

/// Call after rolling back the failed effect. Back off 1, 2, 4, 8 seconds,
/// then park the event until an authorized operator requests replay.
pub async fn fail(pool: &PgPool, lease: &Lease) -> Result<bool> {
    let result = sqlx::query(
        "UPDATE outbox_deliveries SET failures=failures+1, lease_id=NULL,
             available_at=clock_timestamp()+interval '1 second' * (1 << failures)
         WHERE event_id=$1 AND consumer=$2 AND lease_id=$3 AND available_at>clock_timestamp()",
    )
    .bind(lease.event_id)
    .bind(&lease.consumer)
    .bind(lease.lease_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn alert_count(pool: &PgPool) -> Result<i64> {
    sqlx::query_scalar("SELECT count(*) FROM outbox_deliveries WHERE failures=5")
        .fetch_one(pool)
        .await
}

/// The operator boundary must authorize the actor and supply a non-sensitive reason.
pub async fn replay(
    pool: &PgPool,
    event_id: Uuid,
    consumer: &str,
    actor: Uuid,
    reason: &str,
) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        "UPDATE outbox_deliveries SET failures=0,available_at=clock_timestamp()
         WHERE event_id=$1 AND consumer=$2 AND failures=5",
    )
    .bind(event_id)
    .bind(consumer)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() == 0 {
        tx.rollback().await?;
        return Ok(false);
    }
    sqlx::query("INSERT INTO operator_audit (id,actor_id,action,reason) VALUES ($1,$2,$3,$4)")
        .bind(Uuid::new_v4())
        .bind(actor)
        .bind(format!("outbox.replay/{consumer}/{event_id}"))
        .bind(reason)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}
