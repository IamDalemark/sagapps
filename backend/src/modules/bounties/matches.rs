use crate::{
    modules::{identity::erasure::account_digest, verification::verified_fact},
    platform::outbox,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgExecutor, PgPool, Postgres, Transaction};
use std::time::Duration as Wait;
use uuid::Uuid;

const TOPIC: &str = "ReadingVerified";
const CONSUMER: &str = "bounties";
const EVALUATED_TOPIC: &str = "BonusEvaluated";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum BonusDisposition {
    Pending,
    None {
        policy_version: String,
        reason: String,
    },
    Matched {
        offer_id: Uuid,
        amount_micro_sgp: i64,
        policy_version: String,
        forfeited: bool,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifiedEvent {
    version: u8,
    reading_id: Uuid,
}

#[derive(sqlx::FromRow)]
struct OfferRow {
    id: Uuid,
    bonus_micro_sgp: i64,
    policy_version: String,
    eligible_modalities: Vec<String>,
}

pub async fn process_next(db: &PgPool) -> Result<bool, sqlx::Error> {
    let Some(lease) = outbox::lease(db, TOPIC, CONSUMER).await? else {
        return Ok(false);
    };
    if let Err(error) = apply(db, &lease).await {
        outbox::fail(db, &lease).await?;
        return Err(error);
    }
    Ok(true)
}

pub async fn run(db: PgPool) {
    loop {
        match process_next(&db).await {
            Ok(true) => continue,
            Ok(false) => {}
            Err(_) => eprintln!("bounties delivery failed"),
        }
        tokio::time::sleep(Wait::from_secs(1)).await;
    }
}

pub async fn bonus_disposition<'e>(
    db: impl PgExecutor<'e>,
    reading_id: Uuid,
) -> Result<BonusDisposition, sqlx::Error> {
    let row = sqlx::query_as::<_, (String, Option<Uuid>, i64, String, String, Option<DateTime<Utc>>)>(
        "SELECT e.outcome, e.offer_id, e.amount_micro_sgp, e.policy_version, e.reason, m.forfeited_at
         FROM bonus_evaluations e
         LEFT JOIN offer_matches m ON m.reading_id = e.reading_id
         WHERE e.reading_id = $1",
    )
    .bind(reading_id)
    .fetch_optional(db)
    .await?;

    Ok(match row {
        None => BonusDisposition::Pending,
        Some((outcome, Some(offer_id), amount_micro_sgp, policy_version, _, forfeited_at))
            if outcome == "matched" =>
        {
            BonusDisposition::Matched {
                offer_id,
                amount_micro_sgp,
                policy_version,
                forfeited: forfeited_at.is_some(),
            }
        }
        Some((_, _, _, policy_version, reason, _)) => BonusDisposition::None {
            policy_version,
            reason,
        },
    })
}

async fn apply(db: &PgPool, lease: &outbox::Lease) -> Result<(), sqlx::Error> {
    let Some(mut tx) = outbox::begin_effect(db, lease).await? else {
        return Ok(());
    };
    if let Err(error) = consume(&mut tx, lease).await {
        tx.rollback().await?;
        return Err(error);
    }
    tx.commit().await
}

async fn consume(
    tx: &mut Transaction<'_, Postgres>,
    lease: &outbox::Lease,
) -> Result<(), sqlx::Error> {
    let event: VerifiedEvent = serde_json::from_value(lease.payload.clone())
        .map_err(|_| sqlx::Error::Protocol("invalid ReadingVerified event".into()))?;
    if event.version != 1 || lease.business_key != event.reading_id.to_string() {
        return Err(sqlx::Error::Protocol(
            "invalid ReadingVerified version or key".into(),
        ));
    }

    if let Some((outcome, offer_id, amount_micro_sgp, policy_version)) =
        sqlx::query_as::<_, (String, Option<Uuid>, i64, String)>(
            "SELECT outcome, offer_id, amount_micro_sgp, policy_version
             FROM bonus_evaluations WHERE reading_id=$1",
        )
        .bind(event.reading_id)
        .fetch_optional(&mut **tx)
        .await?
    {
        emit_evaluated(
            tx,
            event.reading_id,
            &outcome,
            offer_id,
            amount_micro_sgp,
            &policy_version,
        )
        .await?;
        return Ok(());
    }

    let Some(fact) = verified_fact(&mut **tx, event.reading_id).await? else {
        return Ok(());
    };
    let Some((received_at, outcome, deadline)) =
        sqlx::query_as::<_, (DateTime<Utc>, String, DateTime<Utc>)>(
            "SELECT r.received_at, r.outcome, d.deadline
             FROM readings r
             JOIN decisions d ON d.reading_id = r.id
             WHERE r.id = $1",
        )
        .bind(event.reading_id)
        .fetch_optional(&mut **tx)
        .await?
    else {
        return Ok(());
    };

    if fact.captured_at < received_at - Duration::hours(48)
        || fact.captured_at > received_at + Duration::minutes(5)
        || fact.decided_at > deadline
        || fact.decided_at > fact.captured_at + Duration::hours(72)
    {
        return record_none(tx, event.reading_id, &fact.policy_version, "outside_window").await;
    }

    let offer = sqlx::query_as::<_, OfferRow>(
        "SELECT id, bonus_micro_sgp, policy_version, eligible_modalities
         FROM offers
         WHERE cell = $1 AND carrier = $2
           AND starts_at <= $3
           AND $3 < LEAST(ends_at, COALESCE(effective_closed_at, ends_at))
         FOR SHARE",
    )
    .bind(&fact.cell)
    .bind(&fact.carrier)
    .bind(fact.captured_at)
    .fetch_optional(&mut **tx)
    .await?;

    let Some(offer) = offer else {
        let safety_closed: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT FROM offers
                WHERE cell = $1 AND carrier = $2
                  AND effective_closed_at IS NOT NULL
                  AND effective_closed_at <= $3
                  AND $3 < ends_at
            )",
        )
        .bind(&fact.cell)
        .bind(&fact.carrier)
        .bind(fact.captured_at)
        .fetch_one(&mut **tx)
        .await?;
        let reason = if safety_closed {
            "safety_closed"
        } else {
            "no_active_offer"
        };
        return record_none(tx, event.reading_id, &fact.policy_version, reason).await;
    };

    if !offer.eligible_modalities.contains(&outcome) {
        return record_none(
            tx,
            event.reading_id,
            &offer.policy_version,
            "ineligible_modality",
        )
        .await;
    }

    let in_roster: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM offer_rosters WHERE offer_id=$1 AND account_id=$2 FOR SHARE)",
    )
    .bind(offer.id)
    .bind(fact.account_id)
    .fetch_one(&mut **tx)
    .await?;
    if !in_roster {
        return record_none(tx, event.reading_id, &offer.policy_version, "not_in_roster").await;
    }

    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 502))")
        .bind(format!("{}:{}", offer.id, fact.account_id))
        .execute(&mut **tx)
        .await?;

    let (reserved, matched) = sqlx::query_as::<_, (i64, i64)>(
        "SELECT reserved_micro_sgp, matched_micro_sgp
         FROM bonus_reservations WHERE offer_id=$1 FOR UPDATE",
    )
    .bind(offer.id)
    .fetch_one(&mut **tx)
    .await?;

    let digest = account_digest(fact.account_id);
    let inserted = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO offer_matches (
            offer_id, account_digest, account_id, reading_id, amount_micro_sgp, policy_version
         ) VALUES ($1,$2,$3,$4,$5,$6)
         ON CONFLICT (offer_id, account_digest) DO NOTHING
         RETURNING reading_id",
    )
    .bind(offer.id)
    .bind(&digest)
    .bind(fact.account_id)
    .bind(event.reading_id)
    .bind(offer.bonus_micro_sgp)
    .bind(&offer.policy_version)
    .fetch_optional(&mut **tx)
    .await?;

    if inserted.is_some() {
        if matched + offer.bonus_micro_sgp > reserved {
            return Err(sqlx::Error::Protocol(
                "bonus reservation ceiling exceeded".into(),
            ));
        }
        sqlx::query(
            "UPDATE bonus_reservations
             SET matched_micro_sgp = matched_micro_sgp + $2
             WHERE offer_id = $1",
        )
        .bind(offer.id)
        .bind(offer.bonus_micro_sgp)
        .execute(&mut **tx)
        .await?;
        return record_matched(
            tx,
            event.reading_id,
            offer.id,
            offer.bonus_micro_sgp,
            &offer.policy_version,
        )
        .await;
    }

    let existing_reading: Uuid = sqlx::query_scalar(
        "SELECT reading_id FROM offer_matches WHERE offer_id=$1 AND account_digest=$2",
    )
    .bind(offer.id)
    .bind(&digest)
    .fetch_one(&mut **tx)
    .await?;

    if existing_reading == event.reading_id {
        return record_matched(
            tx,
            event.reading_id,
            offer.id,
            offer.bonus_micro_sgp,
            &offer.policy_version,
        )
        .await;
    }

    record_none(
        tx,
        event.reading_id,
        &offer.policy_version,
        "already_matched_offer",
    )
    .await
}

async fn record_matched(
    tx: &mut Transaction<'_, Postgres>,
    reading_id: Uuid,
    offer_id: Uuid,
    amount_micro_sgp: i64,
    policy_version: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO bonus_evaluations (reading_id, outcome, offer_id, amount_micro_sgp, policy_version, reason)
         VALUES ($1, 'matched', $2, $3, $4, 'matched')
         ON CONFLICT (reading_id) DO NOTHING",
    )
    .bind(reading_id)
    .bind(offer_id)
    .bind(amount_micro_sgp)
    .bind(policy_version)
    .execute(&mut **tx)
    .await?;
    emit_evaluated(
        tx,
        reading_id,
        "matched",
        Some(offer_id),
        amount_micro_sgp,
        policy_version,
    )
    .await
}

async fn record_none(
    tx: &mut Transaction<'_, Postgres>,
    reading_id: Uuid,
    policy_version: &str,
    reason: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO bonus_evaluations (reading_id, outcome, offer_id, amount_micro_sgp, policy_version, reason)
         VALUES ($1, 'none', NULL, 0, $2, $3)
         ON CONFLICT (reading_id) DO NOTHING",
    )
    .bind(reading_id)
    .bind(policy_version)
    .bind(reason)
    .execute(&mut **tx)
    .await?;
    emit_evaluated(tx, reading_id, "none", None, 0, policy_version).await
}

async fn emit_evaluated(
    tx: &mut Transaction<'_, Postgres>,
    reading_id: Uuid,
    outcome: &str,
    offer_id: Option<Uuid>,
    amount_micro_sgp: i64,
    policy_version: &str,
) -> Result<(), sqlx::Error> {
    outbox::publish(
        tx,
        EVALUATED_TOPIC,
        &reading_id.to_string(),
        &json!({
            "version": 1,
            "reading_id": reading_id,
            "outcome": outcome,
            "offer_id": offer_id,
            "amount_micro_sgp": amount_micro_sgp,
            "policy_version": policy_version,
        }),
    )
    .await?;
    Ok(())
}
