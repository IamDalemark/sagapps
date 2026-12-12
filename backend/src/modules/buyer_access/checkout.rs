use super::{
    Error, Outcome, Tx,
    catalog::{self, Order},
};
use crate::platform::outbox;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ResultCode {
    Success,
    Failure,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Simulation {
    result: ResultCode,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Revenue {
    #[sqlx(rename = "id")]
    pub event_id: Uuid,
    pub order_id: Uuid,
    pub area: String,
    pub week: NaiveDate,
    pub sku: String,
    pub centavos: i64,
    pub policy_version: String,
    pub confirmed_at: DateTime<Utc>,
}

pub async fn revenue(db: &PgPool, event_id: Uuid) -> Result<Option<Revenue>, sqlx::Error> {
    sqlx::query_as("SELECT * FROM revenue_events WHERE id=$1")
        .bind(event_id)
        .fetch_optional(db)
        .await
}

async fn grant(tx: &mut Tx, buyer: Uuid, order: &Order, now: DateTime<Utc>) -> Result<Uuid, Error> {
    let duplicate: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM entitlements g JOIN orders o ON o.id=g.order_id
         WHERE o.buyer_id=$1 AND o.area=$2 AND o.sku=$3 AND (o.sku='area-pass' OR o.week=$4)
           AND g.revoked_at IS NULL AND g.expires_at>$5)",
    )
    .bind(buyer)
    .bind(&order.area)
    .bind(&order.sku)
    .bind(order.week)
    .bind(now)
    .fetch_one(&mut **tx)
    .await?;
    if duplicate {
        return Err(Error::Conflict);
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO entitlements(id,order_id,starts_at,expires_at) VALUES ($1,$2,$3,$4)")
        .bind(id)
        .bind(order.id)
        .bind(now)
        .bind(now + Duration::days(30))
        .execute(&mut **tx)
        .await?;
    let fact = sqlx::query_as::<_, Revenue>(
        "INSERT INTO revenue_events(id,order_id,area,week,sku,centavos,policy_version,confirmed_at)
         SELECT $1,id,area,week,sku,centavos,policy_version,$2 FROM orders WHERE id=$3 RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(now)
    .bind(order.id)
    .fetch_one(&mut **tx)
    .await?;
    outbox::publish(tx, "RevenueRecorded", &order.id.to_string(), &json!(fact)).await?;
    Ok(id)
}

pub(super) async fn simulate(
    tx: &mut Tx,
    buyer: Uuid,
    id: Uuid,
    input: Simulation,
    now: DateTime<Utc>,
) -> Result<Outcome, Error> {
    let mut order =
        sqlx::query_as::<_, Order>("SELECT * FROM orders WHERE id=$1 AND buyer_id=$2 FOR UPDATE")
            .bind(id)
            .bind(buyer)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or(Error::Forbidden)?;
    let status = match input.result {
        ResultCode::Success => "confirmed",
        ResultCode::Failure => "failed",
    };
    if order.status == status {
        let existing = sqlx::query_scalar("SELECT id FROM entitlements WHERE order_id=$1")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await?;
        return Ok(order.outcome(existing));
    }
    if order.status != "pending" {
        return Err(Error::Conflict);
    }
    catalog::recheck(tx, &order, now).await?;
    let entitlement = match input.result {
        ResultCode::Success => Some(grant(tx, buyer, &order, now).await?),
        ResultCode::Failure => None,
    };
    sqlx::query("UPDATE orders SET status=$2 WHERE id=$1")
        .bind(id)
        .bind(status)
        .execute(&mut **tx)
        .await?;
    order.status = status.into();
    Ok(order.outcome(entitlement))
}
