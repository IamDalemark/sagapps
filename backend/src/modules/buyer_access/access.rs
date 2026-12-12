use super::{Error, Outcome, Tx};
use crate::platform::policy::manila_week;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

/// Return the grant ID for an authorized report run. The sales window controls
/// purchases only. Reports must still check snapshot availability on every read.
pub async fn can_read(
    db: &PgPool,
    buyer: Uuid,
    area: &str,
    week: NaiveDate,
    now: DateTime<Utc>,
) -> Result<Option<Uuid>, sqlx::Error> {
    if week >= manila_week(now) {
        return Ok(None);
    }
    sqlx::query_scalar(
        "SELECT g.id FROM entitlements g
         JOIN orders o ON o.id=g.order_id
         JOIN role_grants r ON r.account_id=o.buyer_id AND r.role='buyer'
         JOIN sales_catalog c ON c.area=o.area AND c.week=$3 AND c.released_at<=$4
         WHERE o.buyer_id=$1 AND o.area=$2 AND (o.sku='area-pass' OR o.week=$3)
           AND g.starts_at<=$4 AND g.expires_at>$4 AND g.revoked_at IS NULL
         ORDER BY g.expires_at DESC,g.id LIMIT 1",
    )
    .bind(buyer)
    .bind(area)
    .bind(week)
    .bind(now)
    .fetch_optional(db)
    .await
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Revocation {
    reason: String,
}

pub(super) async fn revoke(
    tx: &mut Tx,
    actor: Uuid,
    id: Uuid,
    input: Revocation,
    now: DateTime<Utc>,
) -> Result<Outcome, Error> {
    let reason = input.reason.trim();
    if reason.is_empty() {
        return Err(Error::Conflict);
    }
    let result = sqlx::query_scalar::<_, String>(
        "UPDATE entitlements g SET revoked_at=$2 FROM orders o
         WHERE g.id=$1 AND g.order_id=o.id AND g.revoked_at IS NULL RETURNING o.policy_version",
    )
    .bind(id)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(Error::Conflict)?;
    sqlx::query(
        "INSERT INTO operator_audit(id,actor_id,action,reason,policy_version,recorded_at)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(Uuid::new_v4())
    .bind(actor)
    .bind(format!("entitlement.revoke/{id}"))
    .bind(reason)
    .bind(result)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    Ok(Outcome {
        resource_id: id,
        response: Some(json!({"id":id,"revoked_at":now})),
    })
}
