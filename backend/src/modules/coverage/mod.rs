mod metrics;
mod slices;

pub use metrics::{EvidenceLevel, Metric, ServiceMetric, ServiceStatus, SliceMetrics, summarize};
pub use slices::{SliceInputs, SliceKey, reduce_verified};

use crate::modules::verification::verified_for_area_week;
use chrono::NaiveDate;
use sqlx::PgExecutor;

/// Coverage's private inputs. Only its publication layer exposes aggregated values.
pub async fn area_week_inputs<'e>(
    db: impl PgExecutor<'e>,
    area: &str,
    week: NaiveDate,
) -> Result<Vec<SliceInputs>, sqlx::Error> {
    let facts = verified_for_area_week(db, area, week).await?;
    Ok(reduce_verified(&facts))
}

mod query;
pub use query::{AreaCoverage, Filters, GapClass, Summary};
pub mod release;
