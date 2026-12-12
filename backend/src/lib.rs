pub mod platform;
use axum::{Json, Router, routing::get};
use serde_json::json;

pub fn router() -> Router {
    platform::http::api(Router::new().route("/health", get(async || Json(json!({"status": "ok"})))))
}
