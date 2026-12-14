use super::ledger;
use crate::{modules::buyer_access::Revenue, platform::outbox};
use sqlx::{Acquire, Error, PgPool, Postgres, Transaction};
use uuid::Uuid;

type Tx<'a> = Transaction<'a, Postgres>;

pub(super) async fn process_next(db: &PgPool) -> Result<bool, Error> {
    let Some(lease) = outbox::lease(db, "RevenueRecorded", "rewards").await? else {
        return Ok(false);
    };
    if let Err(error) = apply(db, &lease).await {
        outbox::fail(db, &lease).await?;
        return Err(error);
    }
    Ok(true)
}

async fn apply(db: &PgPool, lease: &outbox::Lease) -> Result<(), Error> {
    let id: Uuid = serde_json::from_value(lease.payload["event_id"].clone())
        .map_err(|_| Error::Protocol("invalid revenue event".into()))?;
    let Some(mut tx) = outbox::begin_effect(db, lease).await? else {
        return Ok(());
    };
    let order: Uuid = sqlx::query_scalar("SELECT order_id FROM revenue_events WHERE id=$1")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    if order.to_string() != lease.business_key {
        return Err(Error::Protocol("invalid revenue order".into()));
    }
    freeze_revenue(&mut tx, id).await?;
    tx.commit().await
}

/// Serialize replays on the immutable event before consulting live evidence.
/// The pool row also marks a completed split when nobody qualified.
pub async fn freeze_revenue(parent: &mut Tx<'_>, id: Uuid) -> Result<(), Error> {
    let mut tx = parent.begin().await?;
    let event = sqlx::query_as::<_, Revenue>("SELECT * FROM revenue_events WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    let frozen: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT FROM revenue_pools WHERE event_id=$1)")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if frozen {
        return tx.commit().await;
    }
    let allocation: i64 = match event.sku.as_str() {
        "area-week" => 100_000_000,
        "area-pass" => 400_000_000,
        _ => return Err(Error::Protocol("unknown revenue product".into())),
    };
    let pool = allocation / 5;
    // Hash the two fixed-width UUIDs in network byte order. An account
    // tiebreaker keeps even a digest collision deterministic.
    let members: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "WITH eligible AS (
            SELECT v.account_id,v.reading_id,v.evidence_handle,v.captured_at
            FROM verified_facts v JOIN accounts a ON a.id=v.account_id
            JOIN decisions d USING(reading_id)
            WHERE v.area=$1 AND v.week=$2 AND v.decided_at <= $3
              AND a.verified_at <= $3 AND v.captured_at <= $3 AND d.state='verified'
            ORDER BY a.id,v.reading_id FOR SHARE OF a,v,d
         ), members AS (
            SELECT DISTINCT ON (account_id) * FROM eligible
            ORDER BY account_id,captured_at,reading_id
         )
         SELECT account_id,reading_id,evidence_handle FROM members
         ORDER BY sha256(uuid_send($4)||uuid_send(account_id)),account_id",
    )
    .bind(&event.area)
    .bind(event.week)
    .bind(event.confirmed_at)
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let count = i64::try_from(members.len())
        .map_err(|_| Error::Protocol("member count overflow".into()))?;
    sqlx::query("INSERT INTO revenue_pools(event_id,allocation_micro_sgp,pool_micro_sgp,unallocated_micro_sgp)
                 VALUES ($1,$2,$3,$4)")
        .bind(id).bind(allocation).bind(pool).bind(if count == 0 { pool } else { 0 })
        .execute(&mut *tx).await?;
    let budget = format!("budget:revenue:{id}");
    ledger::fund_budget(&mut tx, &format!("allocation/{id}"), &budget, allocation).await?;
    for (rank, (owner, reading, handle)) in (0_i64..).zip(members) {
        let amount = share(pool, count, rank);
        // Keep private IDs out of the append-only ledger.
        let credit = if amount > 0 {
            Some(
                ledger::record_credit(&mut tx, &format!("revenue/{id}/{handle}"), &budget, amount)
                    .await?,
            )
        } else {
            None
        };
        sqlx::query(
            "INSERT INTO earning_decisions(evidence_handle,reading_id,account_id,week,kind,
            reason,policy_version,credit_id,revenue_event_id)
            VALUES ($1,$2,$3,$4,'revenue','revenue_share',$5,$6,$7)",
        )
        .bind(handle)
        .bind(reading)
        .bind(owner)
        .bind(event.week)
        .bind(&event.policy_version)
        .bind(credit)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

fn share(pool: i64, count: i64, rank: i64) -> i64 {
    pool / count + i64::from(rank < pool % count)
}

#[test]
fn ranked_shares_conserve_every_micro_unit() {
    for pool in [20_000_000, 80_000_000] {
        for count in 1..=512 {
            let amounts = (0..count)
                .map(|rank| share(pool, count, rank))
                .collect::<Vec<_>>();
            assert_eq!(amounts.iter().sum::<i64>(), pool);
            assert!(amounts.windows(2).all(|w| w[0] >= w[1]));
            assert!(amounts[0] - amounts.last().unwrap() <= 1);
        }
    }
}
