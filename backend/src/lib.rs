use axum::{Json, Router, routing::get};
use serde_json::json;

pub fn router() -> Router {
    Router::new().route("/v1/health", get(async || Json(json!({"status": "ok"}))))
}
