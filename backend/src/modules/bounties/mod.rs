mod matches;
mod offers;

pub use matches::{BonusDisposition, bonus_disposition, process_next, run};
pub use offers::{
    Candidate, OfferError, PublishOffer, PublishedOffer, candidates, exclude_cell, fund_budget,
    publish,
};

use axum::Router;
use sqlx::PgPool;

pub fn routes() -> Router<PgPool> {
    Router::new()
}
