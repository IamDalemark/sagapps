use crate::platform::policy::Clock;
use sqlx::PgPool;

pub async fn expire_due(db: &PgPool, clock: &dyn Clock) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "WITH due AS (
            SELECT reading_id FROM decisions
            WHERE state IN ('pending','flagged') AND deadline<=$1
            ORDER BY deadline,reading_id LIMIT 100 FOR UPDATE SKIP LOCKED
         ), expired AS (
            UPDATE decisions d
            SET state='expired',reason='deadline_elapsed',revision=d.revision+1,decided_at=$1
            FROM due WHERE d.reading_id=due.reading_id
            RETURNING d.reading_id,d.revision,d.state,d.reason,d.decided_at
         )
         INSERT INTO decision_history(reading_id,revision,state,reason,decided_at)
         SELECT reading_id,revision,state,reason,decided_at FROM expired",
    )
    .bind(clock.now())
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}
