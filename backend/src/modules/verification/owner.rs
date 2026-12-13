use super::facts::eligible_fields;
use crate::modules::identity::sessions::principal;
use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

pub(super) fn routes() -> Router<PgPool> {
    Router::new().route("/me/decisions", get(decision))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lookup {
    reading_id: Uuid,
}

async fn decision(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Query(Lookup { reading_id }): Query<Lookup>,
) -> Result<impl IntoResponse, StatusCode> {
    let owner = principal(&db, &headers).await?.account_id;
    let result = sqlx::query_as::<_, (String, String, DateTime<Utc>, Option<i16>)>(
        "SELECT d.state,d.reason,d.deadline,f.field_mask
         FROM decisions d
         JOIN readings r ON r.id=d.reading_id
         LEFT JOIN verified_facts f ON f.reading_id=d.reading_id
         WHERE d.reading_id=$1 AND r.account_id=$2",
    )
    .bind(reading_id)
    .bind(owner)
    .fetch_optional(&db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let (state, reason, deadline, mask) = result.ok_or(StatusCode::NOT_FOUND)?;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(json!({
            "reading_id":reading_id,"state":state,"reason":reason,"deadline":deadline,
            "eligible_fields":eligible_fields(mask.unwrap_or_default()),
        })),
    ))
}
