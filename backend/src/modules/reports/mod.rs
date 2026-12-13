pub mod comparison;
pub mod csv;
mod preview;
pub mod runs;

use crate::platform::policy::{Clock, SystemClock};
use axum::{
    Extension, Router,
    routing::{get, post},
};
use sqlx::PgPool;
use std::sync::Arc;

pub use runs::purge_expired;

pub fn routes() -> Router<PgPool> {
    routes_with_clock(Arc::new(SystemClock))
}

pub fn routes_with_clock(clock: Arc<dyn Clock>) -> Router<PgPool> {
    Router::new()
        .route("/reports/preview", get(preview::get))
        .route("/reports", post(runs::create).get(runs::list))
        .route("/reports/{id}", get(runs::get))
        .route("/reports/{id}/csv", get(csv::download))
        .layer(Extension(clock))
}
