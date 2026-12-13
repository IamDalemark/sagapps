use crate::{
    modules::coverage::{
        EvidenceLevel, Filters, Metric, ServiceStatus, SliceMetrics,
        release::{Manifest, released_area},
    },
    platform::policy::{Clock, SystemClock, keccak256, parent_area},
};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{Datelike, NaiveDate, Weekday};
use h3o::{CellIndex, Resolution};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::collections::BTreeMap;
use std::sync::Arc;

const CARRIERS: [&str; 3] = ["DITO", "Globe", "Smart"];
const LIMITATIONS: [&str; 4] = [
    "Self-selected pilot participants; does not represent population-wide or specific indoor building coverage.",
    "Slices with fewer than 5 distinct contributors are suppressed and shown as insufficient_data.",
    "Active tests measure short transfers (512 KiB down / 128 KiB up) to the Sagapps endpoint and may reflect slow-start bias.",
    "LTE RSRP and NR SS-RSRP are reported separately and never averaged together.",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapMetric {
    Service,
    Download,
    Upload,
    Latency,
    LteRsrp,
    NrSsRsrp,
}

impl MapMetric {
    fn as_str(self) -> &'static str {
        match self {
            Self::Service => "service",
            Self::Download => "download",
            Self::Upload => "upload",
            Self::Latency => "latency",
            Self::LteRsrp => "lte_rsrp",
            Self::NrSsRsrp => "nr_ss_rsrp",
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Self::Service => "percent",
            Self::Download | Self::Upload => "Mbps",
            Self::Latency => "ms",
            Self::LteRsrp | Self::NrSsRsrp => "dBm",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CellsQuery {
    area: String,
    week: Option<NaiveDate>,
    carrier: Option<String>,
    band: Option<i16>,
    context: Option<String>,
    metric: Option<MapMetric>,
}

pub fn routes() -> Router<PgPool> {
    routes_with_clock(Arc::new(SystemClock))
}

pub fn routes_with_clock(_clock: Arc<dyn Clock>) -> Router<PgPool> {
    Router::new()
        .route("/map/areas", get(list_areas))
        .route("/map/cells", get(list_cells))
}

async fn configured_areas(db: &PgPool) -> Result<BTreeMap<String, Vec<String>>, StatusCode> {
    let cells: Vec<String> = sqlx::query_scalar("SELECT cell FROM pilot_cells ORDER BY cell")
        .fetch_all(db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut areas: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for cell in cells {
        if let Some(area) = cell.parse::<CellIndex>().ok().and_then(parent_area) {
            areas.entry(area.to_string()).or_default().push(cell);
        }
    }
    Ok(areas)
}

fn etag_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|raw| {
            raw.split(',')
                .any(|tag| tag.trim() == etag || tag.trim() == "*")
        })
}

fn selected_value(metrics: &SliceMetrics, metric: MapMetric) -> Value {
    fn from_metric<T: Serialize>(m: Metric<T>, status: Option<ServiceStatus>, unit: &str) -> Value {
        json!({
            "value": m.value,
            "count": m.count,
            "evidence": m.evidence,
            "status": status,
            "unit": unit,
        })
    }
    match metric {
        MapMetric::Service => from_metric(
            metrics.service.failure_percent,
            metrics.service.status,
            metric.unit(),
        ),
        MapMetric::Download => from_metric(metrics.download_mbps, None, metric.unit()),
        MapMetric::Upload => from_metric(metrics.upload_mbps, None, metric.unit()),
        MapMetric::Latency => from_metric(metrics.latency_ms, None, metric.unit()),
        MapMetric::LteRsrp => from_metric(metrics.lte_rsrp_dbm, None, metric.unit()),
        MapMetric::NrSsRsrp => from_metric(metrics.nr_ss_rsrp_dbm, None, metric.unit()),
    }
}

async fn list_areas(State(db): State<PgPool>, headers: HeaderMap) -> Response {
    let areas_map = match configured_areas(&db).await {
        Ok(map) => map,
        Err(status) => return status.into_response(),
    };

    let releases: Vec<Manifest> = match sqlx::query_as(
        "SELECT week, id, version, method, cutoff, generated_at, digest, delayed
         FROM coverage_releases
         WHERE NOT quarantined
         ORDER BY week DESC
         LIMIT 52",
    )
    .fetch_all(&db)
    .await
    {
        Ok(rows) => rows,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let areas: Vec<Value> = areas_map
        .into_iter()
        .filter_map(|(area, cells)| {
            let index: CellIndex = area.parse().ok()?;
            let center = h3o::LatLng::from(index);
            let boundary: Vec<[f64; 2]> = index
                .boundary()
                .iter()
                .map(|c| [c.lat(), c.lng()])
                .collect();
            Some(json!({
                "area": area,
                "label": format!("Iloilo pilot · {}", &index.to_string()[..9]),
                "center": [center.lat(), center.lng()],
                "boundary": boundary,
                "cell_count": cells.len(),
                "cells": cells,
            }))
        })
        .collect();

    let latest_week = releases.first().map(|r| r.week);
    let body = json!({
        "areas": areas,
        "carriers": CARRIERS,
        "releases": releases,
        "latest_week": latest_week,
        "limitations": LIMITATIONS,
    });

    let Ok(digest) = keccak256(&body) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let etag = format!("\"{digest}\"");
    let mut res_headers = HeaderMap::new();
    res_headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=30"),
    );
    if let Ok(val) = HeaderValue::from_str(&etag) {
        res_headers.insert(header::ETAG, val);
    }
    if etag_matches(&headers, &etag) {
        return (StatusCode::NOT_MODIFIED, res_headers).into_response();
    }
    (StatusCode::OK, res_headers, Json(body)).into_response()
}

async fn list_cells(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Query(query): Query<CellsQuery>,
) -> Response {
    let Ok(area_index) = query.area.parse::<CellIndex>() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if area_index.resolution() != Resolution::Seven || area_index.to_string() != query.area {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let carrier = query.carrier.unwrap_or_else(|| "Globe".to_owned());
    let Some(filters) = Filters::new(&carrier, query.band, query.context.as_deref()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if let Some(week) = query.week
        && week.weekday() != Weekday::Mon
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let metric = query.metric.unwrap_or(MapMetric::Service);

    let areas_map = match configured_areas(&db).await {
        Ok(map) => map,
        Err(status) => return status.into_response(),
    };
    if !areas_map.contains_key(&query.area) {
        return StatusCode::NOT_FOUND.into_response();
    }

    let release: Option<Manifest> = match match query.week {
        Some(week) => {
            sqlx::query_as(
                "SELECT week, id, version, method, cutoff, generated_at, digest, delayed
                 FROM coverage_releases WHERE week=$1 AND NOT quarantined",
            )
            .bind(week)
            .fetch_optional(&db)
            .await
        }
        None => {
            sqlx::query_as(
                "SELECT week, id, version, method, cutoff, generated_at, digest, delayed
                 FROM coverage_releases WHERE NOT quarantined ORDER BY week DESC LIMIT 1",
            )
            .fetch_optional(&db)
            .await
        }
    } {
        Ok(r) => r,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let Some(manifest) = release else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let mut tx = match db.begin().await {
        Ok(t) => t,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let area_cov = match released_area(&mut tx, manifest.week, &query.area).await {
        Ok(Some(cov)) => cov,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    if tx.commit().await.is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }

    let etag_input = json!({
        "release_id": manifest.id,
        "release_digest": manifest.digest,
        "area": query.area,
        "week": manifest.week,
        "carrier": carrier,
        "band": query.band,
        "context": query.context,
        "metric": metric,
    });
    let Ok(etag_hex) = keccak256(&etag_input) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let etag = format!("\"{etag_hex}\"");

    let mut res_headers = HeaderMap::new();
    res_headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=60"),
    );
    if let Ok(val) = HeaderValue::from_str(&etag) {
        res_headers.insert(header::ETAG, val);
    }
    if etag_matches(&headers, &etag) {
        return (StatusCode::NOT_MODIFIED, res_headers).into_response();
    }

    let cells: Vec<Value> = area_cov
        .released_cells(filters)
        .into_iter()
        .map(|(cell, summary)| {
            let m = &summary.metrics;
            let selected = selected_value(m, metric);
            let unknown = m.service.failure_percent.evidence == EvidenceLevel::InsufficientData
                && m.download_mbps.evidence == EvidenceLevel::InsufficientData
                && m.upload_mbps.evidence == EvidenceLevel::InsufficientData
                && m.latency_ms.evidence == EvidenceLevel::InsufficientData
                && m.lte_rsrp_dbm.evidence == EvidenceLevel::InsufficientData
                && m.nr_ss_rsrp_dbm.evidence == EvidenceLevel::InsufficientData;
            json!({
                "cell": cell,
                "unknown": unknown,
                "selected": selected,
                "metrics": m,
            })
        })
        .collect();

    let body = json!({
        "area": query.area,
        "week": manifest.week,
        "carrier": carrier,
        "band": query.band,
        "context": query.context,
        "metric": metric.as_str(),
        "unit": metric.unit(),
        "method": manifest.method,
        "release": manifest,
        "etag": etag,
        "cells": cells,
        "limitations": LIMITATIONS,
    });

    (StatusCode::OK, res_headers, Json(body)).into_response()
}
