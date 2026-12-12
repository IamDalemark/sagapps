use super::{Time, authorize};
use crate::platform::http::Page;
use axum::{
    Extension, Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

pub(super) async fn list(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    headers: HeaderMap,
    page: Page,
) -> Result<Json<Value>, StatusCode> {
    let buyer = authorize(&db, &headers, "buyer").await?;
    let cursor = page
        .cursor
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let now: DateTime<Utc> = clock.now();
    let mut rows=sqlx::query_as::<_,(Uuid,Value)>(
        "SELECT o.id,jsonb_build_object(
            'id',o.id,'area',o.area,'week',o.week,'sku',o.sku,'centavos',o.centavos,
            'status', CASE WHEN o.status='pending' AND o.expires_at<=$3 THEN 'expired' ELSE o.status END,
            'expires_at',o.expires_at,'policy_version',o.policy_version,'simulated',true,
            'entitlement_id',g.id,'starts_at',g.starts_at,'access_expires_at',g.expires_at,
            'revoked_at',g.revoked_at,'duration_days',30)
         FROM orders o LEFT JOIN entitlements g ON g.order_id=o.id
         WHERE o.buyer_id=$1 AND ($2::uuid IS NULL OR (o.quoted_at,o.id) <
            (SELECT quoted_at,id FROM orders WHERE id=$2 AND buyer_id=$1))
         ORDER BY o.quoted_at DESC,o.id DESC LIMIT $4",
    )
    .bind(buyer)
    .bind(cursor)
    .bind(now)
    .bind(i64::from(page.limit)+1)
    .fetch_all(&db)
    .await
    .map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?;
    let limit = usize::from(page.limit);
    let next = if rows.len() > limit {
        rows.truncate(limit);
        rows.last().map(|row| row.0)
    } else {
        None
    };
    let orders: Vec<_> = rows.into_iter().map(|row| row.1).collect();
    Ok(Json(json!({"orders":orders,"next_cursor":next})))
}
