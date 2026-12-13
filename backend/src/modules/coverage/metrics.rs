use super::SliceInputs;
use serde::Serialize;

pub(super) const MIN_CONTRIBUTORS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceLevel {
    InsufficientData,
    LimitedEvidence,
    SufficientEvidence,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, serde::Deserialize)]
pub struct Metric<T> {
    pub value: Option<T>,
    pub count: Option<usize>,
    pub evidence: EvidenceLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceStatus {
    MostlyAvailable,
    Intermittent,
    ObservedDeadZone,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, serde::Deserialize)]
pub struct ServiceMetric {
    #[serde(flatten)]
    pub failure_percent: Metric<f64>,
    pub status: Option<ServiceStatus>,
    #[serde(skip)]
    pub failures: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct SliceMetrics {
    pub service: ServiceMetric,
    pub download_mbps: Metric<f64>,
    pub upload_mbps: Metric<f64>,
    pub latency_ms: Metric<i64>,
    pub lte_rsrp_dbm: Metric<f64>,
    pub nr_ss_rsrp_dbm: Metric<f64>,
}

pub(super) fn metric<T>(count: usize, calculate: impl FnOnce() -> T) -> Metric<T> {
    let evidence = match count {
        0..MIN_CONTRIBUTORS => EvidenceLevel::InsufficientData,
        MIN_CONTRIBUTORS..10 => EvidenceLevel::LimitedEvidence,
        _ => EvidenceLevel::SufficientEvidence,
    };
    if count < MIN_CONTRIBUTORS {
        return Metric {
            value: None,
            count: None,
            evidence,
        };
    }
    Metric {
        value: Some(calculate()),
        count: Some(count),
        evidence,
    }
}

fn median_middle_sum<T: Copy + Ord + Into<i128>>(values: &[T]) -> i128 {
    let mut ordered = values.to_vec();
    ordered.sort_unstable();
    ordered[(ordered.len() - 1) / 2].into() + ordered[ordered.len() / 2].into()
}

fn speed(values: &[i64]) -> Metric<f64> {
    // The sum of the middle pair is double the median kbps. Round to a tenth of a Mbps.
    metric(values.len(), || {
        ((median_middle_sum(values) + 100) / 200) as f64 / 10.0
    })
}

fn signal(values: &[i16]) -> Metric<f64> {
    metric(values.len(), || median_middle_sum(values) as f64 / 2.0)
}

fn service(values: &[bool]) -> ServiceMetric {
    let count = values.len();
    let failures = values.iter().filter(|&&available| !available).count();
    service_ratio(failures, count)
}

pub(super) fn service_ratio(failures: usize, count: usize) -> ServiceMetric {
    let status = (count >= MIN_CONTRIBUTORS).then(|| {
        // Compare exact ratios before formatting the percentage.
        let failures = failures as u128 * 5;
        let count = count as u128;
        if failures >= count * 4 {
            ServiceStatus::ObservedDeadZone
        } else if failures >= count {
            ServiceStatus::Intermittent
        } else {
            ServiceStatus::MostlyAvailable
        }
    });
    ServiceMetric {
        failure_percent: metric(count, || 100.0 * failures as f64 / count as f64),
        status,
        failures: status.map(|_| failures),
    }
}

/// Missing inputs and a slice below every publication threshold serialize identically.
pub fn summarize(input: Option<&SliceInputs>) -> SliceMetrics {
    let service_values = input
        .map(|row| row.service_available.as_slice())
        .unwrap_or_default();
    let download = input
        .map(|row| row.download_kbps.as_slice())
        .unwrap_or_default();
    let upload = input
        .map(|row| row.upload_kbps.as_slice())
        .unwrap_or_default();
    let latency = input
        .map(|row| row.latency_ms.as_slice())
        .unwrap_or_default();
    let signal_values = |kind| {
        input
            .and_then(|row| row.signal_dbm.get(kind))
            .map(Vec::as_slice)
            .unwrap_or_default()
    };
    SliceMetrics {
        service: service(service_values),
        download_mbps: speed(download),
        upload_mbps: speed(upload),
        latency_ms: metric(latency.len(), || {
            ((median_middle_sum(latency) + 1) / 2) as i64
        }),
        lte_rsrp_dbm: signal(signal_values("lte_rsrp")),
        nr_ss_rsrp_dbm: signal(signal_values("nr_ss_rsrp")),
    }
}
