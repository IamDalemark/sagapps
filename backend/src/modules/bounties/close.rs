use super::offers::{OfferError, audit, clean_reason};
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

type Tx<'a> = Transaction<'a, Postgres>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClosedOffer {
    pub offer_id: Uuid,
    pub effective_closed_at: DateTime<Utc>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleasedReservation {
    pub offer_id: Uuid,
    pub released_micro_sgp: i64,
    pub committed_micro_sgp: i64,
}

pub async fn safety_close(
    tx: &mut Tx<'_>,
    actor: Uuid,
    offer_id: Uuid,
    reason: &str,
    effective_at: DateTime<Utc>,
) -> Result<ClosedOffer, OfferError> {
    let reason = clean_reason(reason)?.to_owned();
    let row = sqlx::query_as::<_, (DateTime<Utc>, DateTime<Utc>, Option<DateTime<Utc>>)>(
        "SELECT starts_at, ends_at, effective_closed_at FROM offers WHERE id=$1 FOR UPDATE",
    )
    .bind(offer_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(OfferError::NotFound)?;

    let (starts_at, ends_at, existing_close) = row;
    if existing_close.is_some() {
        return Err(OfferError::AlreadyClosed);
    }
    if effective_at < starts_at || effective_at > ends_at {
        return Err(OfferError::InvalidInput);
    }

    sqlx::query(
        "UPDATE offers SET effective_closed_at=$2, close_reason=$3, closed_by=$4 WHERE id=$1",
    )
    .bind(offer_id)
    .bind(effective_at)
    .bind(&reason)
    .bind(actor)
    .execute(&mut **tx)
    .await?;

    audit(
        tx,
        actor,
        &format!("bounty.offer.close/{offer_id}"),
        &reason,
    )
    .await?;

    Ok(ClosedOffer {
        offer_id,
        effective_closed_at: effective_at,
        reason,
    })
}

pub async fn release_due(
    tx: &mut Tx<'_>,
    now: DateTime<Utc>,
) -> Result<Vec<ReleasedReservation>, sqlx::Error> {
    let horizon = now - Duration::hours(72);
    let due: Vec<(Uuid, String, i64, i64, i64, DateTime<Utc>)> = sqlx::query_as(
        "SELECT r.offer_id, r.budget_id, r.reserved_micro_sgp, r.matched_micro_sgp,
                r.forfeited_micro_sgp, LEAST(o.ends_at, COALESCE(o.effective_closed_at, o.ends_at)) AS effective_close
         FROM bonus_reservations r
         JOIN offers o ON o.id = r.offer_id
         WHERE r.released_at IS NULL
           AND LEAST(o.ends_at, COALESCE(o.effective_closed_at, o.ends_at)) <= $1
         ORDER BY effective_close, r.offer_id
         FOR UPDATE OF r",
    )
    .bind(horizon)
    .fetch_all(&mut **tx)
    .await?;

    let mut released = Vec::new();
    for (offer_id, budget_id, reserved, matched, forfeited, effective_close) in due {
        let pending_decisions: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT FROM readings rd
                LEFT JOIN decisions d ON d.reading_id = rd.id
                WHERE rd.captured_at < $1
                  AND (d.state IS NULL OR d.state IN ('pending', 'flagged'))
            )",
        )
        .bind(effective_close)
        .fetch_one(&mut **tx)
        .await?;
        if pending_decisions {
            continue;
        }

        let pending_evaluations: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT FROM outbox_events e
                JOIN verified_facts vf ON vf.reading_id::text = e.business_key
                LEFT JOIN outbox_deliveries d ON d.event_id = e.id AND d.consumer = 'bounties'
                WHERE e.topic = 'ReadingVerified'
                  AND vf.captured_at < $1
                  AND d.completed_at IS NULL
            )",
        )
        .bind(effective_close)
        .fetch_one(&mut **tx)
        .await?;
        if pending_evaluations {
            continue;
        }

        let unused = reserved - matched;
        let committed = matched - forfeited;
        sqlx::query("SELECT 1 FROM bounty_budgets WHERE id=$1 FOR UPDATE")
            .bind(&budget_id)
            .fetch_one(&mut **tx)
            .await?;

        sqlx::query(
            "UPDATE bounty_budgets
             SET reserved_micro_sgp = reserved_micro_sgp - $2,
                 committed_micro_sgp = committed_micro_sgp + $3,
                 updated_at = $4
             WHERE id = $1",
        )
        .bind(&budget_id)
        .bind(reserved)
        .bind(committed)
        .bind(now)
        .execute(&mut **tx)
        .await?;

        sqlx::query(
            "UPDATE bonus_reservations
             SET released_micro_sgp = $2, released_at = $3
             WHERE offer_id = $1",
        )
        .bind(offer_id)
        .bind(unused)
        .bind(now)
        .execute(&mut **tx)
        .await?;

        released.push(ReleasedReservation {
            offer_id,
            released_micro_sgp: unused,
            committed_micro_sgp: committed,
        });
    }

    Ok(released)
}

pub async fn maintain_releases(db: &sqlx::PgPool, now: DateTime<Utc>) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    release_due(&mut tx, now).await?;
    tx.commit().await
}
