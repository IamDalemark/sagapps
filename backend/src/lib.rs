pub mod platform;
pub mod modules {
    pub mod bounties;
    pub mod buyer_access;
    pub mod coverage;
    pub mod identity;
    pub mod measurements;
    pub mod proofs;
    pub mod public_map;
    pub mod reports;
    pub mod rewards;
    pub mod verification;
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
    platform::http::api(
        health()
            .merge(modules::identity::routes().with_state(db.clone()))
            .merge(modules::bounties::routes().with_state(db.clone()))
            .merge(modules::buyer_access::routes().with_state(db.clone()))
            .merge(modules::measurements::routes().with_state(db.clone()))
            .merge(modules::proofs::routes().with_state(db.clone()))
            .merge(modules::public_map::routes().with_state(db.clone()))
            .merge(modules::reports::routes().with_state(db.clone()))
            .merge(modules::rewards::routes().with_state(db.clone()))
            .merge(modules::verification::routes().with_state(db)),
    )
}
