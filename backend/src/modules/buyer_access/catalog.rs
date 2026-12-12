use super::{Error, Outcome, Tx};
use crate::platform::policy::manila_week;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use h3o::{CellIndex, Resolution};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Quote {
    sku: String,
    area: String,
    week: NaiveDate,
}

#[derive(sqlx::FromRow, Serialize)]
pub(super) struct Order {
    pub id: Uuid,
    pub sku: String,
    pub area: String,
    pub week: NaiveDate,
    pub centavos: i64,
    pub policy_version: String,
    pub expires_at: DateTime<Utc>,
    pub status: String,
}

impl Order {
    pub fn outcome(&self, grant: Option<Uuid>) -> Outcome {
        let mut data = json!(self);
        data["simulated"] = json!(true);
        data["entitlement_id"] = json!(grant);
        data["duration_days"] = json!(30);
        Outcome {
            resource_id: self.id,
            response: Some(data),
        }
    }
}

// Rank released weeks before testing the sales switch. Disabling a recent
// release must never re-open an older week or shift a pass's attribution.
async fn terms(
    tx: &mut Tx,
    area: &str,
    week: NaiveDate,
    sku: &str,
    now: DateTime<Utc>,
) -> Result<(i64, String), Error> {
    let cell = area.parse::<CellIndex>().map_err(|_| Error::Conflict)?;
    if cell.resolution() != Resolution::Seven || cell.to_string() != area {
        return Err(Error::Conflict);
    }
    let centavos = match sku {
        "area-week" => 50_000,
        "area-pass" => 200_000,
        _ => return Err(Error::Conflict),
    };
    let policy = sqlx::query_scalar::<_, String>(
        "SELECT policy_version FROM sales_areas WHERE area=$1 AND enabled FOR SHARE",
    )
    .bind(area)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(Error::Conflict)?;
    let calendar = sqlx::query_as::<_, (NaiveDate, bool)>(
        "SELECT week,enabled FROM sales_catalog
         WHERE area=$1 AND week<$2 AND released_at<=$3
         ORDER BY week DESC LIMIT 2 FOR SHARE",
    )
    .bind(area)
    .bind(manila_week(now))
    .bind(now)
    .fetch_all(&mut **tx)
    .await?;
    if !calendar
        .iter()
        .take(if sku == "area-pass" { 1 } else { 2 })
        .any(|&(date, enabled)| date == week && enabled)
    {
        return Err(Error::Conflict);
    }
    Ok((centavos, policy))
}

pub(super) async fn recheck(tx: &mut Tx, order: &Order, now: DateTime<Utc>) -> Result<(), Error> {
    let (price, policy) = terms(tx, &order.area, order.week, &order.sku, now).await?;
    if price != order.centavos || policy != order.policy_version || order.expires_at <= now {
        return Err(Error::Conflict);
    }
    Ok(())
}

pub(super) async fn quote(
    tx: &mut Tx,
    buyer: Uuid,
    input: Quote,
    now: DateTime<Utc>,
) -> Result<Outcome, Error> {
    let (price, policy) = terms(tx, &input.area, input.week, &input.sku, now).await?;
    let order=sqlx::query_as::<_,Order>(
        "INSERT INTO orders (id,buyer_id,sku,area,week,centavos,policy_version,quoted_at,expires_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(buyer)
    .bind(input.sku)
    .bind(input.area)
    .bind(input.week)
    .bind(price)
    .bind(policy)
    .bind(now)
    .bind(now+Duration::minutes(10))
    .fetch_one(&mut **tx)
    .await?;
    Ok(order.outcome(None))
}
