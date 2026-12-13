use crate::modules::measurements::{Evidence, Observation, ProbeEvidence};
use chrono::Duration;

pub(super) struct Screening {
    pub state: &'static str,
    pub reason: &'static str,
}

pub(super) fn screen(evidence: &Evidence) -> Screening {
    let Some(observation) = evidence.observation() else {
        return Screening {
            state: "rejected",
            reason: "invalid_observation",
        };
    };
    if !evidence.valid_signature() {
        return Screening {
            state: "rejected",
            reason: "invalid_signature",
        };
    }
    if evidence.captured_at < evidence.received_at - Duration::hours(48)
        || evidence.captured_at > evidence.received_at + Duration::minutes(5)
    {
        return Screening {
            state: "rejected",
            reason: "outside_window",
        };
    }
    if evidence.installation_account != evidence.account_id {
        return Screening {
            state: "flagged",
            reason: "installation_owner_mismatch",
        };
    }
    if observation.outcome == "measured" {
        let Some(probe) = evidence.probe.as_deref() else {
            return Screening {
                state: "flagged",
                reason: "missing_probe_receipt",
            };
        };
        if !consistent_probe(probe, &observation) {
            return Screening {
                state: "flagged",
                reason: "inconsistent_probe_receipt",
            };
        }
        if probe.overlaps_or_repeats {
            return Screening {
                state: "flagged",
                reason: "overlapping_or_repeated_probe",
            };
        }
        match probe.endpoint_healthy {
            Some(true) => {}
            Some(false) => {
                return Screening {
                    state: "flagged",
                    reason: "endpoint_unhealthy",
                };
            }
            None => {
                return Screening {
                    state: "flagged",
                    reason: "endpoint_health_unknown",
                };
            }
        }
    }
    Screening {
        state: "pending",
        reason: "awaiting_corroboration",
    }
}

fn consistent_probe(probe: &ProbeEvidence, observation: &Observation) -> bool {
    let [ping1, ping2, ping3] = probe.pings.as_slice() else {
        return false;
    };
    let (Some(download), Some(upload), Some(latency)) = (
        observation.download_kbps,
        observation.upload_kbps,
        observation.latency_ms,
    ) else {
        return false;
    };
    if observation.probe_id != Some(probe.id)
        || probe.download_bytes != 524288
        || probe.upload_bytes != 131072
        || ![
            probe.started_at,
            *ping1,
            *ping2,
            *ping3,
            probe.downloaded_at,
            probe.upload_started_at,
            probe.uploaded_at,
        ]
        .is_sorted()
        || probe.uploaded_at >= probe.started_at + Duration::seconds(15)
        || observation.captured_at < probe.started_at - Duration::seconds(15)
        || observation.captured_at > probe.uploaded_at + Duration::seconds(15)
    {
        return false;
    }
    // An integer kbps result describes a duration range after flooring. The
    // receive interval must fit inside the corresponding client upload time.
    let download_bits = f64::from(probe.download_bytes) * 8.0;
    let upload_bits = f64::from(probe.upload_bytes) * 8.0;
    let minimum_total_ms = download_bits / (f64::from(download) + 1.0)
        + upload_bits / (f64::from(upload) + 1.0)
        + 2.0 * f64::from(latency);
    let maximum_upload_ms = upload_bits / f64::from(upload);
    let received_ms = (probe.uploaded_at - probe.upload_started_at).num_milliseconds();
    minimum_total_ms < 15_000.0 && (received_ms as f64) <= maximum_upload_ms
}
