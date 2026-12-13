use super::comparison::{ReportMetric, ReportPayload, SliceRow};
use super::runs::{load_authorized_run, private_no_store_headers};
use crate::{
    modules::identity::{roles, sessions::principal},
    platform::policy::Clock,
};
use axum::{
    Extension,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use sqlx::PgPool;
use std::fmt::Write as _;
use std::sync::Arc;
use uuid::Uuid;

pub const CSV_HEADER: &str = "release_id,week_start,area,cell,carrier,band,context,metric,unit,value,sample_count,confidence,status";

pub fn escape_text_cell(raw: &str) -> String {
    let needs_prefix = raw
        .trim_start_matches(' ')
        .starts_with(['=', '+', '-', '@', '\t', '\r']);
    let neutralized = if needs_prefix {
        format!("'{raw}")
    } else {
        raw.to_owned()
    };
    if neutralized.contains([',', '"', '\n', '\r']) {
        let escaped = neutralized.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        neutralized
    }
}

fn extract_csv_fields(row: &SliceRow, metric: ReportMetric) -> (String, String, String, String) {
    let m = &row.metrics;
    match metric {
        ReportMetric::Service => {
            let value = m
                .service
                .failure_percent
                .value
                .map(|v| format!("{v:.1}"))
                .unwrap_or_default();
            let count = m
                .service
                .failure_percent
                .count
                .map(|c| c.to_string())
                .unwrap_or_default();
            let conf = enum_snake(&m.service.failure_percent.evidence);
            let status = m
                .service
                .status
                .map(|s| enum_snake(&s))
                .unwrap_or_else(|| "suppressed".to_owned());
            (value, count, conf, status)
        }
        ReportMetric::Download => metric_fields(
            m.download_mbps.value.map(|v| format!("{v:.1}")),
            m.download_mbps.count,
            &m.download_mbps.evidence,
        ),
        ReportMetric::Upload => metric_fields(
            m.upload_mbps.value.map(|v| format!("{v:.1}")),
            m.upload_mbps.count,
            &m.upload_mbps.evidence,
        ),
        ReportMetric::Latency => metric_fields(
            m.latency_ms.value.map(|v| v.to_string()),
            m.latency_ms.count,
            &m.latency_ms.evidence,
        ),
        ReportMetric::LteRsrp => metric_fields(
            m.lte_rsrp_dbm.value.map(|v| format!("{v:.1}")),
            m.lte_rsrp_dbm.count,
            &m.lte_rsrp_dbm.evidence,
        ),
        ReportMetric::NrSsRsrp => metric_fields(
            m.nr_ss_rsrp_dbm.value.map(|v| format!("{v:.1}")),
            m.nr_ss_rsrp_dbm.count,
            &m.nr_ss_rsrp_dbm.evidence,
        ),
    }
}

fn metric_fields(
    value: Option<String>,
    count: Option<usize>,
    evidence: &crate::modules::coverage::EvidenceLevel,
) -> (String, String, String, String) {
    let conf = enum_snake(evidence);
    match (value, count) {
        (Some(v), Some(c)) => (v, c.to_string(), conf, "published".to_owned()),
        _ => (String::new(), String::new(), conf, "suppressed".to_owned()),
    }
}

fn enum_snake<T: serde::Serialize>(val: &T) -> String {
    serde_json::to_value(val)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub fn render_csv(report: &ReportPayload) -> String {
    let mut rows: Vec<&SliceRow> = report.slices.iter().collect();
    rows.sort_by(|a, b| {
        a.cell
            .cmp(&b.cell)
            .then_with(|| a.carrier.cmp(&b.carrier))
            .then_with(|| a.band.cmp(&b.band))
            .then_with(|| a.context.cmp(&b.context))
    });

    let metrics: &[ReportMetric] = match &report.params.metric {
        Some(m) => std::slice::from_ref(m),
        None => &ReportMetric::ALL,
    };

    let mut out = String::with_capacity(256 + rows.len() * metrics.len() * 128);
    out.push_str(CSV_HEADER);
    out.push('\n');

    let release_id = escape_text_cell(&report.release.id.to_string());
    let week_start = escape_text_cell(&report.params.week.to_string());
    let area = escape_text_cell(&report.params.area);

    for row in rows {
        let cell = escape_text_cell(&row.cell);
        let carrier = escape_text_cell(&row.carrier);
        let context = escape_text_cell(&row.context);
        for &metric in metrics {
            let (value, count, confidence, status) = extract_csv_fields(row, metric);
            let _ = writeln!(
                out,
                "{},{},{},{},{},{},{},{},{},{},{},{},{}",
                release_id,
                week_start,
                area,
                cell,
                carrier,
                row.band,
                context,
                escape_text_cell(metric.csv_name()),
                escape_text_cell(metric.unit()),
                value,
                count,
                escape_text_cell(&confidence),
                escape_text_cell(&status),
            );
        }
    }
    out
}

pub(super) async fn download(
    State(db): State<PgPool>,
    Extension(clock): Extension<Arc<dyn Clock>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Response {
    let account = match principal(&db, &headers).await {
        Ok(p) => p.account_id,
        Err(status) => return status.into_response(),
    };
    if let Err(status) = roles::require(&db, account, "buyer").await {
        return status.into_response();
    }
    let run = match load_authorized_run(&db, account, id, clock.now()).await {
        Ok(r) => r,
        Err(status) => return status.into_response(),
    };
    let csv = render_csv(&run.snapshot.0);
    let mut res_headers = private_no_store_headers();
    res_headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    if let Ok(disp) =
        HeaderValue::from_str(&format!("attachment; filename=\"report-{}.csv\"", run.id))
    {
        res_headers.insert(header::CONTENT_DISPOSITION, disp);
    }
    res_headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    (StatusCode::OK, res_headers, Body::from(csv)).into_response()
}
