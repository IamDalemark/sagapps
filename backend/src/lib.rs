pub mod platform;
pub mod modules {
    pub mod identity;
}

use axum::{Json, Router, routing::get};
use serde_json::json;
use sqlx::PgPool;

fn health() -> Router {
    Router::new().route("/health", get(async || Json(json!({"status":"ok"}))))
}

pub fn router() -> Router {
    platform::http::api(health())
}

pub fn application(db: PgPool) -> Router {
    platform::http::api(health().merge(modules::identity::routes().with_state(db)))
}
