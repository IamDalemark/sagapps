use crate::platform::outbox;
use serde_json::json;
use sqlx::{Acquire, Error, Postgres, Transaction};
use uuid::Uuid;

type Tx<'a> = Transaction<'a, Postgres>;
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, PartialEq, Eq)]
pub enum CreditState {
    AwaitingFunding,
    Payable,
    Reversed,
}

fn validate_budget(key: &str) -> Result<()> {
    if key
        .strip_prefix("budget:")
        .is_some_and(|name| !name.trim().is_empty())
    {
        Ok(())
    } else {
        Err(Error::Protocol("invalid rewards budget".into()))
    }
}

async fn ensure_accounts(tx: &mut Tx<'_>, keys: &[&str]) -> Result<()> {
    sqlx::query(
        "INSERT INTO ledger_accounts(key)
         SELECT DISTINCT key FROM unnest($1::text[]) AS key ORDER BY key
         ON CONFLICT DO NOTHING",
    )
    .bind(keys)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn post(
    tx: &mut Tx<'_>,
    source: &str,
    debit: &str,
    credit: &str,
    amount: i64,
) -> Result<Uuid> {
    ensure_accounts(tx, &[debit, credit]).await?;
    sqlx::query_scalar(
        "INSERT INTO ledger_entries(id,source_key,debit,credit,amount_micro_sgp)
         VALUES ($1,$2,$3,$4,$5) RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(source)
    .bind(debit)
    .bind(credit)
    .bind(amount)
    .fetch_one(&mut **tx)
    .await
}

pub async fn balance(tx: &mut Tx<'_>, key: &str) -> Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT balance_micro_sgp FROM ledger_accounts WHERE key=$1")
            .bind(key)
            .fetch_optional(&mut **tx)
            .await?
            .unwrap_or_default(),
    )
}

async fn lock_budget(tx: &mut Tx<'_>, budget: &str) -> Result<i64> {
    ensure_accounts(tx, &[budget]).await?;
    sqlx::query_scalar(
        "SELECT balance_micro_sgp FROM ledger_accounts WHERE key=$1 FOR NO KEY UPDATE",
    )
    .bind(budget)
    .fetch_one(&mut **tx)
    .await
}

pub async fn fund_budget(tx: &mut Tx<'_>, source: &str, budget: &str, amount: i64) -> Result<Uuid> {
    validate_budget(budget)?;
    let mut effect = tx.begin().await?;
    let id = post(&mut effect, source, "issuance", budget, amount).await?;
    effect.commit().await?;
    Ok(id)
}

pub async fn record_credit(
    tx: &mut Tx<'_>,
    source: &str,
    budget: &str,
    amount: i64,
) -> Result<Uuid> {
    validate_budget(budget)?;
    let mut effect = tx.begin().await?;
    let id = Uuid::new_v4();
    let (obligation, funding) = if lock_budget(&mut effect, budget).await? >= amount {
        let posting = post(
            &mut effect,
            source,
            budget,
            &format!("payable:{id}"),
            amount,
        )
        .await?;
        (None, Some(posting))
    } else {
        let posting = post(
            &mut effect,
            source,
            "obligations",
            &format!("awaiting:{id}"),
            amount,
        )
        .await?;
        (Some(posting), None)
    };
    sqlx::query(
        "INSERT INTO reward_credits(id,source_key,budget,amount_micro_sgp,obligation_entry,funding_entry)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(id)
    .bind(source)
    .bind(budget)
    .bind(amount)
    .bind(obligation)
    .bind(funding)
    .execute(&mut *effect)
    .await?;
    outbox::publish(
        &mut effect,
        "CreditPosted",
        &id.to_string(),
        &json!({"version":1,"credit_id":id}),
    )
    .await?;
    effect.commit().await?;
    Ok(id)
}

pub async fn credit_state(tx: &mut Tx<'_>, id: Uuid) -> Result<CreditState> {
    let (awaiting, payable): (Option<i64>, Option<i64>) = sqlx::query_as(
        "SELECT awaiting.balance_micro_sgp, payable.balance_micro_sgp
         FROM reward_credits c
         LEFT JOIN ledger_accounts awaiting ON awaiting.key='awaiting:' || c.id::text
         LEFT JOIN ledger_accounts payable ON payable.key='payable:' || c.id::text
         WHERE c.id=$1",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await?;
    Ok(if payable.unwrap_or(0) > 0 {
        CreditState::Payable
    } else if awaiting.unwrap_or(0) > 0 {
        CreditState::AwaitingFunding
    } else {
        CreditState::Reversed
    })
}

/// Fund the complete obligation once. An insufficient budget leaves it pending.
pub async fn fund_credit(tx: &mut Tx<'_>, id: Uuid) -> Result<bool> {
    let mut effect = tx.begin().await?;
    let (budget, amount, funding): (String, i64, Option<Uuid>) = sqlx::query_as(
        "SELECT budget,amount_micro_sgp,funding_entry FROM reward_credits WHERE id=$1 FOR UPDATE",
    )
    .bind(id)
    .fetch_one(&mut *effect)
    .await?;
    let funded = match credit_state(&mut effect, id).await? {
        CreditState::Payable => true,
        CreditState::AwaitingFunding
            if funding.is_none() && lock_budget(&mut effect, &budget).await? >= amount =>
        {
            post(
                &mut effect,
                &format!("clear-obligation/{id}"),
                &format!("awaiting:{id}"),
                "obligations",
                amount,
            )
            .await?;
            let posting = post(
                &mut effect,
                &format!("fund-credit/{id}"),
                &budget,
                &format!("payable:{id}"),
                amount,
            )
            .await?;
            sqlx::query("UPDATE reward_credits SET funding_entry=$2 WHERE id=$1")
                .bind(id)
                .bind(posting)
                .execute(&mut *effect)
                .await?;
            true
        }
        _ => false,
    };
    effect.commit().await?;
    Ok(funded)
}

pub async fn correct(tx: &mut Tx<'_>, original: Uuid, source: &str, reason: &str) -> Result<Uuid> {
    let mut effect = tx.begin().await?;
    let id = sqlx::query_scalar(
        "INSERT INTO ledger_entries(id,source_key,debit,credit,amount_micro_sgp,corrects,reason)
         SELECT $1,$2,credit,debit,amount_micro_sgp,id,$4 FROM ledger_entries WHERE id=$3
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(source)
    .bind(original)
    .bind(reason)
    .fetch_one(&mut *effect)
    .await?;
    effect.commit().await?;
    Ok(id)
}
