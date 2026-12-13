use crate::modules::coverage::{
    AreaCoverage, EvidenceLevel, Filters, Metric, ServiceStatus, SliceKey, SliceMetrics, Summary,
    release::Manifest,
};
use crate::platform::policy::keccak256;
use chrono::{Datelike, NaiveDate, Weekday};
use h3o::{CellIndex, Resolution};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub const METHODOLOGY_VERSION: i32 = 1;

pub const LIMITATIONS: [&str; 5] = [
    "Self-selected pilot participants; results describe participating devices and not population-wide or specific indoor building coverage.",
    "Slices with fewer than 5 distinct contributors are suppressed and reported as insufficient_data.",
    "Active tests measure short transfers (512 KiB download / 128 KiB upload) to the Sagapps endpoint and may reflect slow-start bias.",
    "Paired carrier comparisons include only identical visible (cell, week, band, context, metric) slices; non-overlapping slices never contribute.",
    "Chain anchoring proves batch commitment integrity only; it does not certify physical measurement accuracy or report calculations.",
];

const ALL_CARRIERS: [&str; 3] = ["DITO", "Globe", "Smart"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportMetric {
    Service,
    Download,
    Upload,
    Latency,
    LteRsrp,
    NrSsRsrp,
}

impl ReportMetric {
    pub const ALL: [Self; 6] = [
        Self::Service,
        Self::Download,
        Self::Upload,
        Self::Latency,
        Self::LteRsrp,
        Self::NrSsRsrp,
    ];

    pub fn csv_name(self) -> &'static str {
        match self {
            Self::Service => "service_failure_pct",
            Self::Download => "download_mbps",
            Self::Upload => "upload_mbps",
            Self::Latency => "latency_ms",
            Self::LteRsrp => "lte_rsrp_dbm",
            Self::NrSsRsrp => "nr_ss_rsrp_dbm",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::Service => "percent",
            Self::Download | Self::Upload => "Mbps",
            Self::Latency => "ms",
            Self::LteRsrp | Self::NrSsRsrp => "dBm",
        }
    }

    pub fn higher_is_better(self) -> bool {
        matches!(
            self,
            Self::Download | Self::Upload | Self::LteRsrp | Self::NrSsRsrp
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportParams {
    pub area: String,
    pub week: NaiveDate,
    pub carriers: Vec<String>,
    pub band: Option<i16>,
    pub context: Option<String>,
    pub metric: Option<ReportMetric>,
}

impl ReportParams {
    pub fn new(
        area: String,
        week: NaiveDate,
        carriers: Option<Vec<String>>,
        band: Option<i16>,
        context: Option<String>,
        metric: Option<ReportMetric>,
    ) -> Result<Self, &'static str> {
        let parsed: CellIndex = area.parse().map_err(|_| "invalid area")?;
        if parsed.resolution() != Resolution::Seven || parsed.to_string() != area {
            return Err("invalid area resolution");
        }
        if week.weekday() != Weekday::Mon {
            return Err("invalid week");
        }
        if !matches!(band, None | Some(0..=3)) {
            return Err("invalid band");
        }
        if !matches!(
            context.as_deref(),
            None | Some("indoor" | "outdoor" | "unknown")
        ) {
            return Err("invalid context");
        }
        let mut set = BTreeSet::new();
        match carriers {
            None => {
                for carrier in ALL_CARRIERS {
                    set.insert(carrier.to_owned());
                }
            }
            Some(list) if !list.is_empty() => {
                for carrier in list {
                    if !ALL_CARRIERS.contains(&carrier.as_str()) {
                        return Err("invalid carrier");
                    }
                    set.insert(carrier);
                }
            }
            Some(_) => return Err("empty carriers"),
        }
        Ok(Self {
            area,
            week,
            carriers: set.into_iter().collect(),
            band,
            context,
            metric,
        })
    }

    fn matches(&self, key: &SliceKey) -> bool {
        self.carriers.iter().any(|c| c == &key.carrier)
            && self.band.is_none_or(|b| b == key.band)
            && self.context.as_deref().is_none_or(|c| c == key.context)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseInfo {
    pub id: uuid::Uuid,
    pub version: i32,
    pub method: String,
    pub cutoff: chrono::DateTime<chrono::Utc>,
    pub generated_at: chrono::DateTime<chrono::Utc>,
    pub digest: String,
    pub delayed: bool,
}

impl From<&Manifest> for ReleaseInfo {
    fn from(m: &Manifest) -> Self {
        Self {
            id: m.id,
            version: m.version,
            method: m.method.clone(),
            cutoff: m.cutoff,
            generated_at: m.generated_at,
            digest: m.digest.clone(),
            delayed: m.delayed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeadZoneSlice {
    pub cell: String,
    pub carrier: String,
    pub band: i16,
    pub context: String,
    pub failure_percent: f64,
    pub observation_count: usize,
    pub confidence: EvidenceLevel,
    pub status: ServiceStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SliceRow {
    pub cell: String,
    pub carrier: String,
    pub band: i16,
    pub context: String,
    pub metrics: SliceMetrics,
    pub service_failures: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CarrierPairComparison {
    pub carrier_a: String,
    pub carrier_b: String,
    pub metric: ReportMetric,
    pub metric_name: String,
    pub unit: String,
    pub comparable: bool,
    pub intersection_size: usize,
    pub overlapping_cells: Vec<String>,
    pub carrier_a_value: Option<f64>,
    pub carrier_a_count: Option<usize>,
    pub carrier_b_value: Option<f64>,
    pub carrier_b_count: Option<usize>,
    pub better_carrier: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BandValue {
    pub band: i16,
    pub band_label: String,
    pub value: f64,
    pub count: usize,
    pub confidence: EvidenceLevel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeakComparison {
    pub cell: String,
    pub carrier: String,
    pub context: String,
    pub metric: ReportMetric,
    pub metric_name: String,
    pub unit: String,
    pub bands: Vec<BandValue>,
    pub best_band: i16,
    pub worst_band: i16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportPayload {
    pub methodology_version: i32,
    pub methodology: serde_json::Value,
    pub limitations: Vec<String>,
    pub release: ReleaseInfo,
    pub params: ReportParams,
    pub configured_cell_count: usize,
    pub publishable_cell_count: usize,
    pub carrier_columns: BTreeMap<String, Summary>,
    pub dead_zones: Vec<DeadZoneSlice>,
    pub slices: Vec<SliceRow>,
    pub carrier_comparisons: Vec<CarrierPairComparison>,
    pub peak_comparisons: Vec<PeakComparison>,
    pub report_digest: String,
}

pub fn build_report(
    release: ReleaseInfo,
    area_cov: &AreaCoverage,
    params: ReportParams,
) -> ReportPayload {
    let mut carrier_columns = BTreeMap::new();
    for carrier in &params.carriers {
        if let Some(filters) = Filters::new(carrier, params.band, params.context.as_deref()) {
            carrier_columns.insert(carrier.clone(), area_cov.area_summary(filters));
        }
    }

    let mut slices = Vec::new();
    let mut publishable_cells = BTreeSet::new();
    let mut dead_zones = Vec::new();

    for (key, metrics) in area_cov.visible_slices() {
        if !params.matches(key) {
            continue;
        }
        if has_visible_metric(metrics, params.metric) {
            publishable_cells.insert(key.cell.clone());
        }
        if params.metric.is_none_or(|m| m == ReportMetric::Service)
            && metrics.service.status == Some(ServiceStatus::ObservedDeadZone)
            && let (Some(pct), Some(count)) = (
                metrics.service.failure_percent.value,
                metrics.service.failure_percent.count,
            )
        {
            dead_zones.push(DeadZoneSlice {
                cell: key.cell.clone(),
                carrier: key.carrier.clone(),
                band: key.band,
                context: key.context.clone(),
                failure_percent: pct,
                observation_count: count,
                confidence: metrics.service.failure_percent.evidence,
                status: ServiceStatus::ObservedDeadZone,
            });
        }
        slices.push(SliceRow {
            cell: key.cell.clone(),
            carrier: key.carrier.clone(),
            band: key.band,
            context: key.context.clone(),
            service_failures: metrics.service.failures,
            metrics: metrics.clone(),
        });
    }
    slices.sort_by(|a, b| {
        a.cell
            .cmp(&b.cell)
            .then_with(|| a.carrier.cmp(&b.carrier))
            .then_with(|| a.band.cmp(&b.band))
            .then_with(|| a.context.cmp(&b.context))
    });

    let metrics_scope: Vec<ReportMetric> = match params.metric {
        Some(m) => vec![m],
        None => ReportMetric::ALL.to_vec(),
    };

    let carrier_comparisons = compare_carriers(&slices, &params.carriers, &metrics_scope);
    let peak_comparisons = compare_peaks(&slices, &metrics_scope);

    let methodology = json!({
        "version": METHODOLOGY_VERSION,
        "count_unit": "observations_across_slices",
        "median_method": "median_of_visible_slice_medians",
        "service_method": "summed_failures_over_summed_observations",
        "minimum_contributors_per_slice": 5,
        "signal_separation": "lte_rsrp_and_nr_ss_rsrp_never_averaged",
        "comparison_rule": "identical_visible_slice_intersection_only",
    });

    let digest_input = json!({
        "methodology_version": METHODOLOGY_VERSION,
        "release_id": release.id,
        "release_digest": release.digest,
        "params": params,
        "slices": slices,
        "carrier_comparisons": carrier_comparisons,
        "peak_comparisons": peak_comparisons,
    });
    let report_digest = keccak256(&digest_input).unwrap_or_default();

    ReportPayload {
        methodology_version: METHODOLOGY_VERSION,
        methodology,
        limitations: LIMITATIONS.iter().map(|s| (*s).to_owned()).collect(),
        release,
        params,
        configured_cell_count: area_cov.cells().len(),
        publishable_cell_count: publishable_cells.len(),
        carrier_columns,
        dead_zones,
        slices,
        carrier_comparisons,
        peak_comparisons,
        report_digest,
    }
}

fn has_visible_metric(m: &SliceMetrics, filter: Option<ReportMetric>) -> bool {
    match filter {
        Some(metric) => extract_metric(m, metric).0.is_some(),
        None => ReportMetric::ALL
            .iter()
            .any(|&metric| extract_metric(m, metric).0.is_some()),
    }
}

fn extract_metric(
    m: &SliceMetrics,
    metric: ReportMetric,
) -> (Option<f64>, Option<usize>, EvidenceLevel) {
    fn from_metric(val: Metric<f64>) -> (Option<f64>, Option<usize>, EvidenceLevel) {
        (val.value, val.count, val.evidence)
    }
    match metric {
        ReportMetric::Service => from_metric(m.service.failure_percent),
        ReportMetric::Download => from_metric(m.download_mbps),
        ReportMetric::Upload => from_metric(m.upload_mbps),
        ReportMetric::Latency => (
            m.latency_ms.value.map(|v| v as f64),
            m.latency_ms.count,
            m.latency_ms.evidence,
        ),
        ReportMetric::LteRsrp => from_metric(m.lte_rsrp_dbm),
        ReportMetric::NrSsRsrp => from_metric(m.nr_ss_rsrp_dbm),
    }
}

fn aggregate_overlapping(rows: &[&SliceRow], metric: ReportMetric) -> (Option<f64>, Option<usize>) {
    if rows.is_empty() {
        return (None, None);
    }
    if metric == ReportMetric::Service {
        let (failures, count) = rows
            .iter()
            .filter_map(|row| {
                let count = row.metrics.service.failure_percent.count?;
                let fails = row.service_failures.or_else(|| {
                    row.metrics
                        .service
                        .failure_percent
                        .value
                        .map(|pct| ((pct * count as f64) / 100.0).round() as usize)
                })?;
                Some((fails, count))
            })
            .fold((0usize, 0usize), |(f, n), (x, y)| (f + x, n + y));
        if count == 0 {
            return (None, None);
        }
        return (Some(100.0 * failures as f64 / count as f64), Some(count));
    }
    let mut count = 0usize;
    let mut values: Vec<f64> = rows
        .iter()
        .filter_map(|row| {
            let (val, c, _) = extract_metric(&row.metrics, metric);
            count += c?;
            val
        })
        .collect();
    if values.is_empty() {
        return (None, None);
    }
    values.sort_unstable_by(f64::total_cmp);
    let a = values[(values.len() - 1) / 2];
    let b = values[values.len() / 2];
    let val = match metric {
        ReportMetric::Download | ReportMetric::Upload => {
            ((a * 10.0).round() + (b * 10.0).round() + 1.0).div_euclid(2.0) / 10.0
        }
        ReportMetric::Latency => ((a.round() as i64 + b.round() as i64 + 1) / 2) as f64,
        ReportMetric::LteRsrp | ReportMetric::NrSsRsrp => (a + b) / 2.0,
        ReportMetric::Service => unreachable!(),
    };
    (Some(val), Some(count))
}

fn compare_carriers(
    slices: &[SliceRow],
    carriers: &[String],
    metrics: &[ReportMetric],
) -> Vec<CarrierPairComparison> {
    let mut by_carrier: BTreeMap<(&str, &str, i16, &str), &SliceRow> = BTreeMap::new();
    for row in slices {
        by_carrier.insert((&row.carrier, &row.cell, row.band, &row.context), row);
    }
    let mut keys: BTreeSet<(&str, i16, &str)> = BTreeSet::new();
    for row in slices {
        keys.insert((&row.cell, row.band, &row.context));
    }

    let mut comparisons = Vec::new();
    for i in 0..carriers.len() {
        for j in (i + 1)..carriers.len() {
            let ca = &carriers[i];
            let cb = &carriers[j];
            for &metric in metrics {
                let mut rows_a = Vec::new();
                let mut rows_b = Vec::new();
                let mut cells = BTreeSet::new();
                for &(cell, band, context) in &keys {
                    let Some(&ra) = by_carrier.get(&(ca.as_str(), cell, band, context)) else {
                        continue;
                    };
                    let Some(&rb) = by_carrier.get(&(cb.as_str(), cell, band, context)) else {
                        continue;
                    };
                    if extract_metric(&ra.metrics, metric).0.is_some()
                        && extract_metric(&rb.metrics, metric).0.is_some()
                    {
                        rows_a.push(ra);
                        rows_b.push(rb);
                        cells.insert(cell.to_owned());
                    }
                }
                let intersection_size = rows_a.len();
                if intersection_size == 0 {
                    comparisons.push(CarrierPairComparison {
                        carrier_a: ca.clone(),
                        carrier_b: cb.clone(),
                        metric,
                        metric_name: metric.csv_name().to_owned(),
                        unit: metric.unit().to_owned(),
                        comparable: false,
                        intersection_size: 0,
                        overlapping_cells: Vec::new(),
                        carrier_a_value: None,
                        carrier_a_count: None,
                        carrier_b_value: None,
                        carrier_b_count: None,
                        better_carrier: None,
                        status: "no_comparable_evidence".to_owned(),
                    });
                    continue;
                }
                let (val_a, count_a) = aggregate_overlapping(&rows_a, metric);
                let (val_b, count_b) = aggregate_overlapping(&rows_b, metric);
                let better_carrier = val_a.zip(val_b).and_then(|(a, b)| {
                    if (a - b).abs() < 1e-9 {
                        None
                    } else if (metric.higher_is_better() && a > b)
                        || (!metric.higher_is_better() && a < b)
                    {
                        Some(ca.clone())
                    } else {
                        Some(cb.clone())
                    }
                });
                comparisons.push(CarrierPairComparison {
                    carrier_a: ca.clone(),
                    carrier_b: cb.clone(),
                    metric,
                    metric_name: metric.csv_name().to_owned(),
                    unit: metric.unit().to_owned(),
                    comparable: true,
                    intersection_size,
                    overlapping_cells: cells.into_iter().collect(),
                    carrier_a_value: val_a,
                    carrier_a_count: count_a,
                    carrier_b_value: val_b,
                    carrier_b_count: count_b,
                    better_carrier,
                    status: "comparable".to_owned(),
                });
            }
        }
    }
    comparisons
}

fn band_label(band: i16) -> &'static str {
    match band {
        0 => "00:00-06:00 PHT",
        1 => "06:00-12:00 PHT",
        2 => "12:00-18:00 PHT",
        3 => "18:00-24:00 PHT",
        _ => "unknown",
    }
}

fn compare_peaks(slices: &[SliceRow], metrics: &[ReportMetric]) -> Vec<PeakComparison> {
    let mut grouped: BTreeMap<(&str, &str, &str), Vec<&SliceRow>> = BTreeMap::new();
    for row in slices {
        grouped
            .entry((&row.cell, &row.carrier, &row.context))
            .or_default()
            .push(row);
    }

    let mut out = Vec::new();
    for ((cell, carrier, context), group) in grouped {
        for &metric in metrics {
            let mut bands = Vec::new();
            for row in &group {
                let (Some(value), Some(count), confidence) = extract_metric(&row.metrics, metric)
                else {
                    continue;
                };
                bands.push(BandValue {
                    band: row.band,
                    band_label: band_label(row.band).to_owned(),
                    value,
                    count,
                    confidence,
                });
            }
            bands.sort_by_key(|b| b.band);
            if bands.len() < 2 {
                continue;
            }
            let best = bands
                .iter()
                .max_by(|x, y| {
                    if metric.higher_is_better() {
                        x.value.total_cmp(&y.value)
                    } else {
                        y.value.total_cmp(&x.value)
                    }
                })
                .map(|b| b.band)
                .unwrap();
            let worst = bands
                .iter()
                .min_by(|x, y| {
                    if metric.higher_is_better() {
                        x.value.total_cmp(&y.value)
                    } else {
                        y.value.total_cmp(&x.value)
                    }
                })
                .map(|b| b.band)
                .unwrap();
            out.push(PeakComparison {
                cell: cell.to_owned(),
                carrier: carrier.to_owned(),
                context: context.to_owned(),
                metric,
                metric_name: metric.csv_name().to_owned(),
                unit: metric.unit().to_owned(),
                bands,
                best_band: best,
                worst_band: worst,
            });
        }
    }
    out
}
