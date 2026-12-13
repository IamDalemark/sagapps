use crate::platform::policy::{canonical_json, parent_area};
use chrono::{DateTime, Utc};
use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};
use serde::Deserialize;
use serde_json::{Value, value::RawValue};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope<'a> {
    #[serde(borrow)]
    pub payload: &'a RawValue,
    pub signature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub reading_id: Uuid,
    pub installation_id: Uuid,
    pub consent_revision: i64,
    pub captured_at: DateTime<Utc>,
    pub cell: String,
    pub accuracy_m: u16,
    pub carrier: String,
    pub radio: String,
    pub context: String,
    pub automatic: bool,
    pub outcome: String,
    pub signal_type: Option<String>,
    pub signal_dbm: Option<i16>,
    pub download_kbps: Option<u32>,
    pub upload_kbps: Option<u32>,
    pub latency_ms: Option<u32>,
    pub probe_id: Option<Uuid>,
    pub null_reason: Option<String>,
    pub outage_seconds: Option<u32>,
}

impl Observation {
    pub fn parse(raw: &RawValue, payload: &Value) -> Result<Self, &'static str> {
        // Decode the original JSON again so duplicate keys fail typed validation.
        let obs: Self = serde_json::from_str(raw.get()).map_err(|_| "invalid_shape")?;
        obs.validate(payload)?;
        Ok(obs)
    }

    pub(super) fn validate(&self, payload: &Value) -> Result<(), &'static str> {
        if payload.as_object().map(|obj| obj.len()) != Some(19) {
            return Err("invalid_shape");
        }
        let obs = self;
        if obs.reading_id.is_nil()
            || obs.installation_id.is_nil()
            || obs.consent_revision < 1
            || obs.consent_revision > 9_007_199_254_740_991
            || payload["reading_id"].as_str() != Some(&obs.reading_id.to_string())
            || payload["installation_id"].as_str() != Some(&obs.installation_id.to_string())
            || obs.accuracy_m > 100
            || obs.automatic && obs.context != "unknown"
            || !matches!(obs.carrier.as_str(), "Globe" | "Smart" | "DITO")
            || !matches!(obs.context.as_str(), "indoor" | "outdoor" | "unknown")
            || !matches!(obs.radio.as_str(), "LTE" | "NR" | "unknown")
            || obs.cell.parse().ok().and_then(parent_area).is_none()
        {
            return Err("invalid_context");
        }
        let signal = match (
            obs.radio.as_str(),
            obs.signal_type.as_deref(),
            obs.signal_dbm,
        ) {
            (_, None, None) => false,
            ("LTE", Some("lte_rsrp"), Some(-140..=-43))
            | ("NR", Some("nr_ss_rsrp"), Some(-156..=-31)) => true,
            _ => return Err("invalid_signal"),
        };
        let passive = obs.download_kbps.is_none()
            && obs.upload_kbps.is_none()
            && obs.latency_ms.is_none()
            && obs.probe_id.is_none();
        let valid = match obs.outcome.as_str() {
            "measured" => {
                obs.outage_seconds.is_none()
                    && obs.probe_id.is_some_and(|id| !id.is_nil())
                    && payload["probe_id"].as_str()
                        == obs.probe_id.map(|id| id.to_string()).as_deref()
                    && obs.download_kbps.is_some_and(|v| v > 0)
                    && obs.upload_kbps.is_some_and(|v| v > 0)
                    && obs.latency_ms.is_some_and(|v| v <= 15000)
                    && obs.null_reason.as_deref()
                        == if signal {
                            None
                        } else {
                            Some("signal_unavailable")
                        }
            }
            "signal_only" => {
                passive
                    && signal
                    && obs.outage_seconds.is_none()
                    && obs.null_reason.as_deref() == Some("passive")
            }
            "no_service" => {
                passive
                    && !signal
                    && obs.outage_seconds.is_some_and(|v| v >= 30)
                    && obs.null_reason.as_deref() == Some("no_service")
            }
            _ => false,
        };
        if !valid {
            return Err("invalid_metrics");
        }
        Ok(())
    }
}

impl Envelope<'_> {
    pub fn verify(&self, payload: &Value, public_key: &[u8]) -> Option<Vec<u8>> {
        let der = hex::decode(&self.signature).ok()?;
        verify_signature(payload, public_key, &der)?;
        Some(der)
    }
}

pub(super) fn verify_signature(payload: &Value, public_key: &[u8], der: &[u8]) -> Option<()> {
    let data = canonical_json(payload).ok()?;
    let key = VerifyingKey::from_sec1_bytes(public_key).ok()?;
    let sig = Signature::from_der(der).ok()?;
    key.verify(data.as_bytes(), &sig).ok()
}
