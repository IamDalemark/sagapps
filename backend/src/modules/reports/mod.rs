pub mod comparison;
mod preview;

use crate::platform::policy::{Clock, SystemClock};
use axum::{Extension, Router, routing::get};
use sqlx::PgPool;
use std::sync::Arc;

pub fn routes() -> Router<PgPool> {
    routes_with_clock(Arc::new(SystemClock))
}

pub fn routes_with_clock(clock: Arc<dyn Clock>) -> Router<PgPool> {
    Router::new()
        .route("/reports/preview", get(preview::get))
        .layer(Extension(clock))
}
