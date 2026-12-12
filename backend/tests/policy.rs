use chrono::{DateTime, Duration, Utc};
use sagapps::platform::policy::*;
use serde_json::{Value, json};

const PILOT: &str = include_str!("../../fixtures/pilot.json");
const BOUNDARIES: &str = include_str!("../../fixtures/boundaries.json");

#[test]
fn cohort_runs_on_the_configured_clock_and_policy() {
    let pilot = SyntheticPilot::load("synthetic", PILOT).unwrap();
    assert_eq!(pilot.version(), "pilot-v1");
    assert_eq!(pilot.installations().len(), 5);
    for (alias, label) in [(" Globe ", "Globe"), ("SMART", "Smart"), ("dito", "DITO")] {
        assert_eq!(pilot.carrier(alias), Some(label));
    }
    assert_eq!(pilot.carrier("unknown"), None);
    assert!(!pilot.allows("8868752031fffff"));
    let clock = pilot.clock();
    let start = clock.now();
    assert_eq!(start.to_rfc3339(), "2026-12-13T16:00:00+00:00");
    let injected: &dyn Clock = &clock;
    for band in 0..4 {
        clock.set(start + Duration::hours(6 * band));
        assert_eq!(manila_band(injected.now()), band as u32);
        assert_eq!(manila_day(injected.now()).to_string(), "2026-12-14");
    }
}

#[test]
fn synthetic_data_is_opt_in_and_validated() {
    for mode in ["field", "local", "", "unknown"] {
        assert!(SyntheticPilot::load(mode, PILOT).is_err());
    }
    let original: Value = serde_json::from_str(PILOT).unwrap();
    for (path, bad) in [
        ("/synthetic", json!(false)),
        ("/version", json!("")),
        ("/now", json!("INVALID")),
        ("/installations", json!([])),
        (
            "/installations/0/account_id",
            original["installations"][1]["account_id"].clone(),
        ),
        (
            "/installations/0/installation_id",
            original["installations"][1]["installation_id"].clone(),
        ),
        ("/allowed_cells", json!([])),
        ("/allowed_cells/0", json!("876875202ffffff")),
        ("/allowed_cells/0", original["allowed_cells"][1].clone()),
        ("/carrier_aliases", json!({})),
        ("/carrier_aliases/globe", json!("Unknown")),
    ] {
        let mut data = original.clone();
        *data.pointer_mut(path).unwrap() = bad;
        assert!(
            SyntheticPilot::load("synthetic", &data.to_string()).is_err(),
            "{path}"
        );
    }
}

#[test]
fn shared_boundaries() {
    let pilot = SyntheticPilot::load("synthetic", PILOT).unwrap();
    let vectors: Value = serde_json::from_str(BOUNDARIES).unwrap();
    for key in ["h3", "weeks", "digests"] {
        assert!(vectors[key].as_array().unwrap().len() >= 2);
    }
    for v in vectors["h3"].as_array().unwrap() {
        let cell =
            measurement_cell(v["lat"].as_f64().unwrap(), v["lng"].as_f64().unwrap()).unwrap();
        assert_eq!(cell.to_string(), v["cell"]);
        assert!(pilot.allows(&cell.to_string()));
        assert_eq!(parent_area(cell).unwrap().to_string(), v["parent"]);
    }
    assert!(measurement_cell(91., 0.).is_none());
    for v in vectors["weeks"].as_array().unwrap() {
        let utc: DateTime<Utc> = serde_json::from_value(v["utc"].clone()).unwrap();
        assert_eq!(manila_week(utc).to_string(), v["week"]);
    }
    for v in vectors["digests"].as_array().unwrap() {
        assert_eq!(canonical_json(&v["payload"]).unwrap(), v["canonical"]);
        assert_eq!(keccak256(&v["payload"]).unwrap(), v["keccak256"]);
    }
}
