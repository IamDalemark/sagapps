use chrono::{DateTime, Duration, Utc};
use sagapps::{
    modules::{coverage::reduce_verified, verification::VerifiedFact},
    platform::policy::{manila_band, manila_week},
};
use uuid::Uuid;

fn reading(id: u128, account: u128, captured_at: DateTime<Utc>) -> VerifiedFact {
    VerifiedFact {
        reading_id: Uuid::from_u128(id),
        evidence_handle: Uuid::from_u128(id),
        account_id: Uuid::from_u128(account),
        digest: format!("{id:064x}"),
        captured_at,
        decided_at: captured_at + Duration::minutes(1),
        area: "876875202ffffff".into(),
        week: manila_week(captured_at),
        cell: "886875202bfffff".into(),
        carrier: "Globe".into(),
        band: manila_band(captured_at) as i16,
        context: "outdoor".into(),
        consent_revision: 1,
        policy_version: "pilot-v1".into(),
        field_mask: 1,
        service_available: Some(false),
        download_kbps: None,
        upload_kbps: None,
        latency_ms: None,
        signal_type: None,
        signal_dbm: None,
    }
}

fn active(fact: &mut VerifiedFact, download: i64, signal_type: &str, signal_dbm: i16) {
    fact.field_mask = 31;
    fact.service_available = Some(true);
    fact.download_kbps = Some(download);
    fact.upload_kbps = Some(download / 2);
    fact.latency_ms = Some(30);
    fact.signal_type = Some(signal_type.into());
    fact.signal_dbm = Some(signal_dbm);
}

#[test]
fn selects_each_earliest_metric_per_account_with_reading_id_as_tie_breaker() {
    let at: DateTime<Utc> = "2026-12-13T16:05:00Z".parse().unwrap();
    let mut later = reading(7, 1, at + Duration::minutes(1));
    active(&mut later, 20_000, "lte_rsrp", -110);
    let mut tied = reading(6, 1, at + Duration::minutes(1));
    active(&mut tied, 4_000, "lte_rsrp", -100);
    let mut nr = reading(8, 1, at + Duration::minutes(2));
    active(&mut nr, 8_000, "nr_ss_rsrp", -96);
    let mut passive = reading(1, 1, at);
    passive.field_mask = 16;
    passive.service_available = None;
    passive.signal_type = Some("lte_rsrp".into());
    passive.signal_dbm = Some(-90);
    let mut source = vec![
        later,
        tied,
        nr,
        passive,
        reading(5, 1, at),
        reading(2, 2, at),
    ];
    // A second installation for account 1 still contributes only one value per metric.
    for id in 10..110 {
        let mut repeat = reading(id, 1, at + Duration::minutes(3));
        active(&mut repeat, 99_000, "lte_rsrp", -50);
        source.push(repeat);
    }
    let rows = reduce_verified(&source);
    source.reverse();
    assert_eq!(rows, reduce_verified(&source));
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.service_available, [false, false]);
    assert_eq!(row.download_kbps, [4_000]);
    assert_eq!(row.upload_kbps, [2_000]);
    assert_eq!(row.latency_ms, [30]);
    assert_eq!(row.signal_dbm["lte_rsrp"], [-90]);
    assert_eq!(row.signal_dbm["nr_ss_rsrp"], [-96]);
}

#[test]
fn slices_exact_manila_week_band_cell_carrier_and_context() {
    let at: DateTime<Utc> = "2026-12-13T16:00:00Z".parse().unwrap();
    let baseline = reading(1, 1, at);
    let previous_week = reading(2, 1, at - Duration::seconds(1));
    let next_band = reading(3, 1, at + Duration::hours(6));
    let mut next_cell = reading(4, 1, at);
    next_cell.cell = "8868752007fffff".into();
    let mut next_carrier = reading(5, 1, at);
    next_carrier.carrier = "Smart".into();
    let mut indoors = reading(6, 1, at);
    indoors.context = "indoor".into();
    let rows = reduce_verified(&[
        baseline,
        previous_week,
        next_band,
        next_cell,
        next_carrier,
        indoors,
    ]);
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[0].key.week.to_string(), "2026-12-07");
    assert_eq!(rows[0].key.band, 3);
    assert!(
        rows[1..]
            .iter()
            .all(|row| row.key.week.to_string() == "2026-12-14")
    );
    assert!(rows.iter().all(|row| row.service_available == [false]));
}
