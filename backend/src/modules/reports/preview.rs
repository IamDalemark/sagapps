use crate::modules::coverage::{Filters, release::released_area};
use crate::platform::policy::{Clock, manila_week};
use axum::{
    Extension, Json,
    extract::{Query, State},
    http::StatusCode,
};
use chrono::{Datelike, NaiveDate, Weekday};
use h3o::{CellIndex, Resolution};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::sync::Arc;

const CARRIERS: [&str; 3] = ["DITO", "Globe", "Smart"];
const LIMITATIONS: [&str; 4] = [
    "Self-selected pilot participants; does not represent population-wide or specific indoor building coverage.",
    "Slices with fewer than 5 distinct contributors are suppressed and shown as insufficient_data.",
    "Active tests measure short transfers (512 KiB down / 128 KiB up) to the Sagapps endpoint and may reflect slow-start bias.",
    "Chain anchoring verifies batch commitment integrity only; it does not certify physical measurement accuracy or report calculations.",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PreviewQuery {
    area: String,
    week: NaiveDate,
}

pub(super) async fn get(
    State(db): State<PgPool>,
    Extension(clock): Extension<Arc<dyn Clock>>,
    Query(query): Query<PreviewQuery>,
) -> Result<Json<Value>, StatusCode> {
    let cell: CellIndex = query.area.parse().map_err(|_| StatusCode::BAD_REQUEST)?;
    if cell.resolution() != Resolution::Seven
        || cell.to_string() != query.area
        || query.week.weekday() != Weekday::Mon
    {
        return Err(StatusCode::BAD_REQUEST);
    }

    let boundary: Vec<[f64; 2]> = cell
        .boundary()
        .iter()
        .map(|coord| [coord.lat(), coord.lng()])
        .collect();

    let sales_area = sqlx::query_as::<_, (bool, String)>(
        "SELECT enabled, policy_version FROM sales_areas WHERE area=$1",
    )
    .bind(&query.area)
    .fetch_optional(&db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let release_row = sqlx::query_as::<
        _,
        (
            uuid::Uuid,
            i32,
            String,
            chrono::DateTime<chrono::Utc>,
            chrono::DateTime<chrono::Utc>,
            String,
            bool,
            bool,
        ),
    >(
        "SELECT id, version, method, cutoff, generated_at, digest, delayed, quarantined
         FROM coverage_releases WHERE week=$1",
    )
    .bind(query.week)
    .fetch_optional(&db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let Some((id, version, method, cutoff, generated_at, digest, delayed, quarantined)) =
        release_row
    else {
        let is_delayed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM outbox_events WHERE topic='CoverageDelayed' AND business_key=$1)",
        )
        .bind(query.week.to_string())
        .fetch_one(&db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if sales_area.is_none() && !is_delayed {
            return Err(StatusCode::NOT_FOUND);
        }
        return Ok(Json(json!({
            "area": query.area,
            "week": query.week,
            "boundary": boundary,
            "status": if is_delayed { "delayed" } else { "unreleased" },
            "release": null,
            "configured_cell_count": 0,
            "publishable_cell_count": 0,
            "has_publishable_metrics": false,
            "sellable": false,
            "checkout_enabled": false,
            "offers": [],
            "limitations": LIMITATIONS,
        })));
    };

    if quarantined {
        return Ok(Json(json!({
            "area": query.area,
            "week": query.week,
            "boundary": boundary,
            "status": "quarantined",
            "release": null,
            "configured_cell_count": 0,
            "publishable_cell_count": 0,
            "has_publishable_metrics": false,
            "sellable": false,
            "checkout_enabled": false,
            "offers": [],
            "limitations": LIMITATIONS,
        })));
    }

    let mut tx = db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let view = released_area(&mut tx, query.week, &query.area)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let Some(area_cov) = view else {
        if sales_area.is_none() {
            return Err(StatusCode::NOT_FOUND);
        }
        return Ok(Json(json!({
            "area": query.area,
            "week": query.week,
            "boundary": boundary,
            "status": "insufficient_evidence",
            "release": {
                "id": id,
                "version": version,
                "method": method,
                "cutoff": cutoff,
                "generated_at": generated_at,
                "digest": digest,
                "delayed": delayed,
            },
            "configured_cell_count": 0,
            "publishable_cell_count": 0,
            "has_publishable_metrics": false,
            "sellable": false,
            "checkout_enabled": false,
            "offers": [],
            "limitations": LIMITATIONS,
        })));
    };

    let mut configured_cells = std::collections::BTreeSet::new();
    let mut publishable_cells = std::collections::BTreeSet::new();
    for carrier in CARRIERS {
        let cells = area_cov.released_cells(Filters::new(carrier, None, None).unwrap());
        for (cell_id, summary) in cells {
            configured_cells.insert(cell_id.clone());
            let m = &summary.metrics;
            if m.service.failure_percent.value.is_some()
                || m.download_mbps.value.is_some()
                || m.upload_mbps.value.is_some()
                || m.latency_ms.value.is_some()
                || m.lte_rsrp_dbm.value.is_some()
                || m.nr_ss_rsrp_dbm.value.is_some()
            {
                publishable_cells.insert(cell_id);
            }
        }
    }

    let has_publishable_metrics = !publishable_cells.is_empty();
    let now = clock.now();
    let area_enabled = sales_area.as_ref().is_some_and(|(enabled, _)| *enabled);
    let catalog_ok = if has_publishable_metrics && area_enabled && query.week < manila_week(now) {
        let calendar: Vec<(NaiveDate, bool)> = sqlx::query_as(
            "SELECT week, enabled FROM sales_catalog
             WHERE area=$1 AND week<$2 AND released_at<=$3
             ORDER BY week DESC LIMIT 2",
        )
        .bind(&query.area)
        .bind(manila_week(now))
        .bind(now)
        .fetch_all(&db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        (
            calendar
                .first()
                .is_some_and(|&(w, en)| w == query.week && en),
            calendar
                .iter()
                .take(2)
                .any(|&(w, en)| w == query.week && en),
        )
    } else {
        (false, false)
    };

    let sellable = has_publishable_metrics && area_enabled && catalog_ok.1;
    let status = if !has_publishable_metrics {
        "insufficient_evidence"
    } else if sellable {
        "available"
    } else {
        "not_for_sale"
    };

    let mut offers = Vec::new();
    if sellable {
        offers.push(json!({
            "sku": "area-week",
            "centavos": 50_000,
            "label": "Single week report (simulated)",
            "simulated": true,
            "duration_days": 30,
        }));
        if catalog_ok.0 {
            offers.push(json!({
                "sku": "area-pass",
                "centavos": 200_000,
                "label": "Area pass (simulated)",
                "simulated": true,
                "duration_days": 30,
            }));
        }
    }

    Ok(Json(json!({
        "area": query.area,
        "week": query.week,
        "boundary": boundary,
        "status": status,
        "release": {
            "id": id,
            "version": version,
            "method": method,
            "cutoff": cutoff,
            "generated_at": generated_at,
            "digest": digest,
            "delayed": delayed,
        },
        "configured_cell_count": configured_cells.len(),
        "publishable_cell_count": publishable_cells.len(),
        "has_publishable_metrics": has_publishable_metrics,
        "sellable": sellable,
        "checkout_enabled": sellable,
        "offers": offers,
        "limitations": LIMITATIONS,
    })))
}
