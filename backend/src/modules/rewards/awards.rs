use super::ledger;
use crate::{
    modules::{
        bounties::{BonusDisposition, bonus_disposition},
        verification::VerifiedFact,
    },
    platform::{outbox, policy::manila_day},
};
use serde::Deserialize;
use sqlx::{Error, PgPool, Postgres, Transaction};
use std::time::Duration;
use uuid::Uuid;

type Tx<'a> = Transaction<'a, Postgres>;
type Result<T> = std::result::Result<T, Error>;

const BASE_AMOUNT: i64 = 1_000_000;
const BASE_BUDGET: &str = "budget:base";
const CONSUMER: &str = "rewards";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AwardEvent {
    Verified,
    BonusEvaluated,
}

impl AwardEvent {
    fn topic(self) -> &'static str {
        match self {
            Self::Verified => "ReadingVerified",
            Self::BonusEvaluated => "BonusEvaluated",
        }
    }
}

#[derive(Deserialize)]
struct Event {
    version: u8,
    reading_id: Uuid,
}

pub async fn process_next(db: &PgPool, kind: AwardEvent) -> Result<bool> {
    let Some(lease) = outbox::lease(db, kind.topic(), CONSUMER).await? else {
        return Ok(false);
    };
    if let Err(error) = apply(db, kind, &lease).await {
        outbox::fail(db, &lease).await?;
        return Err(error);
    }
    Ok(true)
}

async fn apply(db: &PgPool, kind: AwardEvent, lease: &outbox::Lease) -> Result<()> {
    let event: Event = serde_json::from_value(lease.payload.clone())
        .map_err(|_| Error::Protocol("invalid rewards input event".into()))?;
    if event.version != 1 || lease.business_key != event.reading_id.to_string() {
        return Err(Error::Protocol(
            "invalid rewards input version or key".into(),
        ));
    }
    let Some(mut tx) = outbox::begin_effect(db, lease).await? else {
        return Ok(());
    };
    if let Err(error) = observe(&mut tx, kind, event.reading_id).await {
        tx.rollback().await?;
        return Err(error);
    }
    tx.commit().await
}

pub async fn run(db: PgPool) {
    loop {
        let mut worked = super::revenue::process_next(&db).await.unwrap_or_else(|_| {
            eprintln!("revenue delivery failed");
            false
        });
        for kind in [AwardEvent::Verified, AwardEvent::BonusEvaluated] {
            match process_next(&db, kind).await {
                Ok(progressed) => worked |= progressed,
                Err(_) => eprintln!("rewards delivery failed"),
            }
        }
        if !worked {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}

/// Join the two consumer deliveries in their effect transaction. Locking the
/// owner serializes slot selection and prevents a concurrent account deletion.
pub async fn observe(tx: &mut Tx<'_>, kind: AwardEvent, reading: Uuid) -> Result<()> {
    let owner: Option<Uuid> = sqlx::query_scalar(
        "SELECT a.id FROM accounts a JOIN verified_facts v ON v.account_id=a.id
         WHERE v.reading_id=$1 FOR UPDATE OF a",
    )
    .bind(reading)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(owner) = owner else {
        return Ok(());
    };
    let Some(fact) = sqlx::query_as::<_, VerifiedFact>(
        "SELECT v.* FROM verified_facts v JOIN decisions d USING(reading_id)
         WHERE v.reading_id=$1 AND v.account_id=$2 AND d.state='verified' FOR SHARE OF v,d",
    )
    .bind(reading)
    .bind(owner)
    .fetch_optional(&mut **tx)
    .await?
    else {
        return Ok(());
    };
    let complete: bool = sqlx::query_scalar(
        "INSERT INTO reward_inputs AS r(reading_id,verified,bonus_evaluated) VALUES ($1,$2,NOT $2)
         ON CONFLICT (reading_id) DO UPDATE SET verified=r.verified OR EXCLUDED.verified,
             bonus_evaluated=r.bonus_evaluated OR EXCLUDED.bonus_evaluated
         RETURNING verified AND bonus_evaluated",
    )
    .bind(reading)
    .bind(kind == AwardEvent::Verified)
    .fetch_one(&mut **tx)
    .await?;
    if !complete {
        return Ok(());
    }
    let decided: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM earning_decisions WHERE evidence_handle=$1 AND kind='base')",
    )
    .bind(fact.evidence_handle)
    .fetch_one(&mut **tx)
    .await?;
    if decided {
        return Ok(());
    }

    match bonus_disposition(&mut **tx, reading).await? {
        BonusDisposition::Pending => Err(Error::Protocol("bonus disposition is missing".into())),
        BonusDisposition::None { .. } => {
            let reason = routine_reason(tx, &fact).await?;
            record_base(tx, &fact, reason, reason == "routine").await
        }
        BonusDisposition::Matched {
            forfeited: true, ..
        } => record_base(tx, &fact, "bonus_forfeited", false).await,
        BonusDisposition::Matched {
            offer_id,
            amount_micro_sgp,
            policy_version,
            forfeited: false,
        } => {
            record_base(tx, &fact, "matched_base", true).await?;
            // Bounties already reserved these demo units. Mirror this match
            // into the ledger once and allocate those exact units to its credit.
            let budget = format!("budget:bonus:{offer_id}");
            let source = format!("bonus/{offer_id}/{}", fact.evidence_handle);
            ledger::fund_budget(
                tx,
                &format!("bounty-reservation/{source}"),
                &budget,
                amount_micro_sgp,
            )
            .await?;
            let credit = ledger::record_credit(tx, &source, &budget, amount_micro_sgp).await?;
            record_decision(
                tx,
                &fact,
                Some(offer_id),
                "matched_bonus",
                &policy_version,
                Some(credit),
            )
            .await
        }
    }
}

async fn routine_reason(tx: &mut Tx<'_>, fact: &VerifiedFact) -> Result<&'static str> {
    let day = manila_day(fact.captured_at);
    let (count, same_slice): (i64, bool) = sqlx::query_as(
        "SELECT count(*), COALESCE(bool_or(cell=$3 AND carrier=$4 AND band=$5), false)
         FROM daily_limits WHERE account_id=$1 AND day=$2",
    )
    .bind(fact.account_id)
    .bind(day)
    .bind(&fact.cell)
    .bind(&fact.carrier)
    .bind(fact.band)
    .fetch_one(&mut **tx)
    .await?;
    if same_slice {
        return Ok("routine_slot_used");
    }
    if count >= 4 {
        return Ok("routine_daily_cap");
    }
    sqlx::query(
        "INSERT INTO daily_limits(account_id,day,slot,cell,carrier,band)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(fact.account_id)
    .bind(day)
    .bind(count + 1)
    .bind(&fact.cell)
    .bind(&fact.carrier)
    .bind(fact.band)
    .execute(&mut **tx)
    .await?;
    Ok("routine")
}

async fn record_base(
    tx: &mut Tx<'_>,
    fact: &VerifiedFact,
    reason: &str,
    admitted: bool,
) -> Result<()> {
    let credit = if admitted {
        Some(
            ledger::record_credit(
                tx,
                &format!("base/{}", fact.evidence_handle),
                BASE_BUDGET,
                BASE_AMOUNT,
            )
            .await?,
        )
    } else {
        None
    };
    record_decision(tx, fact, None, reason, &fact.policy_version, credit).await
}

async fn record_decision(
    tx: &mut Tx<'_>,
    fact: &VerifiedFact,
    offer: Option<Uuid>,
    reason: &str,
    policy: &str,
    credit: Option<Uuid>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO earning_decisions(evidence_handle,reading_id,account_id,offer_id,week,kind,
         reason,policy_version,credit_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(fact.evidence_handle)
    .bind(fact.reading_id)
    .bind(fact.account_id)
    .bind(offer)
    .bind(fact.week)
    .bind(if offer.is_some() { "bonus" } else { "base" })
    .bind(reason)
    .bind(policy)
    .bind(credit)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
