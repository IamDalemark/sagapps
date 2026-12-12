pub mod consent;
pub mod erasure;
mod registration;
pub mod roles;
pub mod sessions;
pub mod wallet;

use axum::{Router, http::StatusCode, routing::post};
use sqlx::PgPool;

pub fn routes() -> Router<PgPool> {
    Router::new()
        .merge(sessions::routes())
        .merge(roles::routes())
        .merge(consent::routes())
        .merge(wallet::routes())
        .merge(erasure::routes())
        .route("/auth/register", post(registration::register))
        .route("/auth/verify", post(registration::verify))
        .route("/auth/recover", post(registration::recover))
}

fn internal<E>(_: E) -> StatusCode {
    StatusCode::INTERNAL_SERVER_ERROR
}
