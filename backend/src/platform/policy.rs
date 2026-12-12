use std::{
    collections::{HashMap, HashSet},
    sync::RwLock,
};

use chrono::{DateTime, Datelike, Duration, NaiveDate, Timelike, Utc};
use h3o::{CellIndex, LatLng, Resolution};
use serde::Deserialize;
use serde_json::Value;
use sha3::{Digest, Keccak256};
use uuid::Uuid;

pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

pub struct ManualClock(RwLock<DateTime<Utc>>);

impl ManualClock {
    pub fn set(&self, instant: DateTime<Utc>) {
        *self.0.write().expect("clock poisoned") = instant;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.read().expect("clock poisoned")
    }
}

// Asia/Manila observes UTC+08 throughout the pilot.
const MANILA_OFFSET: Duration = Duration::hours(8);

pub fn manila_day(utc: DateTime<Utc>) -> NaiveDate {
    (utc + MANILA_OFFSET).date_naive()
}

pub fn manila_week(utc: DateTime<Utc>) -> NaiveDate {
    let day = manila_day(utc);
    day - Duration::days(day.weekday().num_days_from_monday().into())
}

/// Zero-based index of the six-hour capture band.
pub fn manila_band(utc: DateTime<Utc>) -> u32 {
    (utc + MANILA_OFFSET).hour() / 6
}

/// Pure conversion for shared math vectors. Ingestion accepts cell IDs only.
pub fn measurement_cell(lat: f64, lng: f64) -> Option<CellIndex> {
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lng) {
        return None;
    }
    Some(LatLng::new(lat, lng).ok()?.to_cell(Resolution::Eight))
}

pub fn parent_area(cell: CellIndex) -> Option<CellIndex> {
    if cell.resolution() != Resolution::Eight {
        return None;
    }
    cell.parent(Resolution::Seven)
}

pub fn canonical_json(payload: &Value) -> serde_json::Result<String> {
    serde_json_canonicalizer::to_string(payload)
}

/// Keccak-256 over the UTF-8 bytes of the RFC 8785 canonical payload.
pub fn keccak256(payload: &Value) -> serde_json::Result<String> {
    let hash = Keccak256::digest(canonical_json(payload)?.as_bytes());
    Ok(format!("0x{hash:x}"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Installation {
    pub account_id: Uuid,
    pub installation_id: Uuid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    synthetic: bool,
    version: String,
    now: DateTime<Utc>,
    allowed_cells: Vec<String>,
    carrier_aliases: HashMap<String, String>,
    installations: [Installation; 5],
}

pub struct SyntheticPilot(Fixture);

#[derive(Debug, thiserror::Error)]
pub enum PolicyError {
    #[error("fixtures require synthetic mode")]
    Mode,
    #[error("invalid synthetic pilot fixture")]
    Invalid,
}

impl SyntheticPilot {
    pub fn load(mode: &str, json: &str) -> Result<Self, PolicyError> {
        if mode != "synthetic" {
            return Err(PolicyError::Mode);
        }
        let data: Fixture = serde_json::from_str(json).map_err(|_| PolicyError::Invalid)?;
        if !data.synthetic
            || data.version.trim().is_empty()
            || data.allowed_cells.is_empty()
            || data.carrier_aliases.is_empty()
        {
            return Err(PolicyError::Invalid);
        }
        let mut cells = HashSet::new();
        for id in &data.allowed_cells {
            let cell: CellIndex = id.parse().map_err(|_| PolicyError::Invalid)?;
            if parent_area(cell).is_none() || cell.to_string() != *id || !cells.insert(cell) {
                return Err(PolicyError::Invalid);
            }
        }
        for (alias, carrier) in &data.carrier_aliases {
            if alias.is_empty()
                || alias.trim().to_ascii_lowercase() != *alias
                || !matches!(carrier.as_str(), "Globe" | "Smart" | "DITO")
            {
                return Err(PolicyError::Invalid);
            }
        }
        let mut ids = HashSet::new();
        for install in &data.installations {
            for id in [install.account_id, install.installation_id] {
                if id.is_nil() || !ids.insert(id) {
                    return Err(PolicyError::Invalid);
                }
            }
        }
        Ok(Self(data))
    }

    pub fn version(&self) -> &str {
        &self.0.version
    }

    pub fn installations(&self) -> &[Installation] {
        &self.0.installations
    }

    pub fn clock(&self) -> ManualClock {
        ManualClock(RwLock::new(self.0.now))
    }

    pub fn allows(&self, cell: &str) -> bool {
        self.0.allowed_cells.iter().any(|id| id == cell)
    }

    pub fn carrier(&self, alias: &str) -> Option<&str> {
        self.0
            .carrier_aliases
            .get(&alias.trim().to_ascii_lowercase())
            .map(String::as_str)
    }
}
