use super::ledger;
use sqlx::{Error, PgPool, Postgres, Transaction};
use uuid::Uuid;

type Tx<'a> = Transaction<'a, Postgres>;
type Result<T> = std::result::Result<T, Error>;
type Payout = [u8; 32];

fn conflict() -> Error {
    Error::Protocol("invalid reward hold transition".into())
}

#[derive(sqlx::FromRow)]
pub struct OpenCredit {
    pub id: Uuid,
    pub amount_micro_sgp: i64,
    pub evidence_handle: Uuid,
}

pub async fn open_credits(db: &PgPool, account: Uuid) -> Result<Vec<OpenCredit>> {
    sqlx::query_as(
        "SELECT s.id,s.amount_micro_sgp,d.evidence_handle FROM reward_states s
        JOIN earning_decisions d ON d.credit_id=s.id
        WHERE d.account_id=$1 AND s.status IN ('payable','awaiting_funding')
        ORDER BY d.sequence",
    )
    .bind(account)
    .fetch_all(db)
    .await
}

async fn lock(tx: &mut Tx<'_>, ids: &[Uuid]) -> Result<()> {
    let rows = sqlx::query("SELECT id FROM reward_credits WHERE id=ANY($1) ORDER BY id FOR UPDATE")
        .bind(ids)
        .fetch_all(&mut **tx)
        .await?;
    if rows.len() != ids.len() {
        return Err(conflict());
    }
    Ok(())
}

pub async fn reserve(db: &PgPool, credits: &[Uuid], payout: Payout) -> Result<()> {
    if credits.is_empty() || payout == [0; 32] {
        return Err(conflict());
    }
    let mut ids = credits.to_vec();
    ids.sort_unstable();
    let mut tx = db.begin().await?;
    let inserted = sqlx::query(
        "INSERT INTO reward_holds(payout_id,credits) VALUES($1,$2) ON CONFLICT DO NOTHING",
    )
    .bind(payout.as_slice())
    .bind(&ids)
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() == 0 {
        let same:bool=sqlx::query_scalar("SELECT credits=$2 AND state='reserved' FROM reward_holds WHERE payout_id=$1 FOR UPDATE")
            .bind(payout.as_slice()).bind(&ids).fetch_one(&mut *tx).await?;
        if !same {
            return Err(conflict());
        }
        return tx.commit().await;
    }
    lock(&mut tx, &ids).await?;
    let eligible: Vec<(Uuid, Uuid, i64)> = sqlx::query_as(
        "SELECT s.id,d.account_id,s.amount_micro_sgp FROM reward_states s
         JOIN earning_decisions d ON s.id=d.credit_id
         JOIN wallet_links w ON w.account_id=d.account_id
         JOIN proof_references r USING(evidence_handle)
         JOIN proof_batches b USING(batch_id)
         WHERE s.id=ANY($1) AND s.status='payable' AND s.wallet_deadline IS NULL
           AND w.address IS NOT NULL AND b.state='confirmed'
         ORDER BY s.id FOR SHARE OF w,b",
    )
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;
    if eligible.len() != ids.len() || eligible.iter().any(|row| row.1 != eligible[0].1) {
        return Err(conflict());
    }
    for (id, _, amount) in eligible {
        ledger::post(
            &mut tx,
            &format!("reserve/{}/{id}", hex::encode(payout)),
            &format!("payable:{id}"),
            &format!("reserved:{id}"),
            amount,
        )
        .await?;
    }
    tx.commit().await
}

pub async fn confirm(db: &PgPool, payout: Payout, transfer_ref: &str) -> Result<()> {
    finish(db, payout, "paid", transfer_ref).await
}

pub async fn release(db: &PgPool, payout: Payout, reason: &str) -> Result<()> {
    finish(db, payout, "released", reason).await
}

async fn finish(db: &PgPool, payout: Payout, state: &str, detail: &str) -> Result<()> {
    if detail.trim().is_empty() {
        return Err(conflict());
    }
    let mut tx = db.begin().await?;
    let (ids, current, previous): (Vec<Uuid>, String, Option<String>) = sqlx::query_as(
        "SELECT credits,state,detail FROM reward_holds WHERE payout_id=$1 FOR UPDATE",
    )
    .bind(payout.as_slice())
    .fetch_one(&mut *tx)
    .await?;
    if current == state && previous.as_deref() == Some(detail) {
        return tx.commit().await;
    }
    if current != "reserved" {
        return Err(conflict());
    }
    lock(&mut tx, &ids).await?;
    let target = if state == "paid" { "paid" } else { "payable" };
    for id in ids {
        let amount = sqlx::query_scalar(
            "SELECT amount_micro_sgp FROM reward_states WHERE id=$1 AND status='reserved'",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        ledger::post(
            &mut tx,
            &format!("{state}/{}/{id}", hex::encode(payout)),
            &format!("reserved:{id}"),
            &format!("{target}:{id}"),
            amount,
        )
        .await?;
    }
    sqlx::query("UPDATE reward_holds SET state=$2,detail=$3 WHERE payout_id=$1")
        .bind(payout.as_slice())
        .bind(state)
        .bind(detail)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}
