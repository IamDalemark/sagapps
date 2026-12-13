mod close;
mod matches;
mod offers;
mod routes;

pub use close::{ClosedOffer, ReleasedReservation, maintain_releases, release_due, safety_close};
pub use matches::{BonusDisposition, bonus_disposition, process_next, run};
pub use offers::{
    Candidate, OfferError, PublishOffer, PublishedOffer, candidates, exclude_cell, fund_budget,
    publish,
};
pub use routes::{routes, routes_with_clock};

pub(crate) fn format_sgp(micro_sgp: i64) -> String {
    let whole = micro_sgp / 1_000_000;
    let frac = (micro_sgp % 1_000_000).abs();
    format!("{whole}.{frac:06}")
}
