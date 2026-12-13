use chrono::{DateTime, Duration, Utc};
use sagapps::{
    modules::{
        coverage::{reduce_verified, summarize},
        verification::VerifiedFact,
    },
    platform::policy::{manila_band, manila_week},
};
use serde_json::{Value, json};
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

#[test]
fn missing_and_sparse_slices_have_identical_public_values() {
    let at: DateTime<Utc> = "2026-12-13T16:05:00Z".parse().unwrap();
    let missing = serde_json::to_value(summarize(None)).unwrap();
    for count in [2, 4] {
        let facts: Vec<_> = (1..=count).map(|id| reading(id, id, at)).collect();
        let rows = reduce_verified(&facts);
        assert_eq!(
            serde_json::to_value(summarize(rows.first())).unwrap(),
            missing
        );
    }
    assert_eq!(
        missing["service"],
        json!({
            "value": null, "count": null, "status": null, "evidence": "insufficient_data",
        })
    );
    assert_eq!(missing["download_mbps"]["count"], Value::Null);
    assert_eq!(missing["lte_rsrp_dbm"]["value"], Value::Null);
    assert_eq!(missing["nr_ss_rsrp_dbm"]["value"], Value::Null);
}

#[test]
fn publishes_exact_service_thresholds_and_only_independently_eligible_metrics() {
    let at: DateTime<Utc> = "2026-12-13T16:05:00Z".parse().unwrap();
    let vectors: Value =
        serde_json::from_str(include_str!("../../fixtures/coverage.json")).unwrap();
    for row in vectors["service"].as_array().unwrap() {
        let values = row["available"].as_array().unwrap();
        let facts: Vec<_> = values
            .iter()
            .enumerate()
            .map(|(i, value)| {
                let id = i as u128 + 1;
                let mut fact = reading(id, id, at);
                if value.as_bool().unwrap() {
                    active(&mut fact, 4000, "lte_rsrp", -90);
                }
                fact
            })
            .collect();
        let rows = reduce_verified(&facts);
        let published = serde_json::to_value(summarize(rows.first())).unwrap();
        assert_eq!(published["service"]["status"], row["status"]);
        assert!(
            (published["service"]["value"].as_f64().unwrap() - row["percent"].as_f64().unwrap())
                .abs()
                < 1e-12
        );
        assert_eq!(published["service"]["count"], values.len());
        assert_eq!(published["service"]["evidence"], "limited_evidence");
        if values.len() == 5 {
            assert_eq!(published["download_mbps"]["value"], Value::Null);
        }
    }
}

#[test]
fn does_not_mix_signal_types_and_rounds_even_medians_after_reduction() {
    let at: DateTime<Utc> = "2026-12-13T16:05:00Z".parse().unwrap();
    let vectors: Value =
        serde_json::from_str(include_str!("../../fixtures/coverage.json")).unwrap();
    let mut facts: Vec<_> = vectors["active"]["downloadKbps"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, value)| {
            let id = i as u128 + 1;
            let mut fact = reading(id, id, at);
            active(
                &mut fact,
                value.as_i64().unwrap(),
                "lte_rsrp",
                -100 + i as i16,
            );
            fact.latency_ms = Some(30 + i as i32);
            fact
        })
        .collect();
    let mut nr = reading(6, 6, at);
    active(&mut nr, 5100, "nr_ss_rsrp", -91);
    nr.latency_ms = Some(35);
    let five = serde_json::to_value(summarize(reduce_verified(&facts).first())).unwrap();
    assert_eq!(
        five["download_mbps"]["value"],
        vectors["active"]["medianMbps"]
    );
    facts.push(nr);
    let six = serde_json::to_value(summarize(reduce_verified(&facts).first())).unwrap();
    assert_eq!(six["download_mbps"]["value"], 5.1);
    assert_eq!(six["latency_ms"]["value"], 33);
    assert_eq!(six["lte_rsrp_dbm"]["count"], 5);
    assert_eq!(six["lte_rsrp_dbm"]["value"], -98.0);
    assert_eq!(six["nr_ss_rsrp_dbm"]["value"], Value::Null);
}

use sagapps::modules::coverage::{AreaCoverage, Filters, GapClass};

fn coverage(facts: &[VerifiedFact]) -> AreaCoverage {
    AreaCoverage::build(
        "876875202ffffff",
        facts[0].week,
        &["886875202bfffff"],
        facts,
    )
    .unwrap()
}

#[test]
fn suppressed_context_is_indistinguishable_from_absence_across_filters() {
    let at = "2026-12-13T16:05:00Z".parse().unwrap();
    let mut facts: Vec<_> = (1..=5).map(|id| reading(id, id, at)).collect();
    let baseline = coverage(&facts);
    for id in 6..10 {
        let mut hidden = reading(id, id, at);
        hidden.context = "indoor".into();
        active(&mut hidden, 99000, "lte_rsrp", -50);
        facts.push(hidden);
    }
    let combined = coverage(&facts);
    for carrier in ["Globe", "Smart", "DITO"] {
        for band in [None, Some(0), Some(1), Some(2), Some(3)] {
            for context in [None, Some("indoor"), Some("outdoor"), Some("unknown")] {
                let f = Filters::new(carrier, band, context).unwrap();
                assert_eq!(
                    json!(combined.released_cells(f)),
                    json!(baseline.released_cells(f))
                );
                assert_eq!(
                    json!(combined.area_summary(f)),
                    json!(baseline.area_summary(f))
                );
            }
        }
    }
    assert!(Filters::new("Globe", Some(4), None).is_none());
    assert!(Filters::new("Globe", None, Some("home")).is_none());
    assert!(Filters::new("other", None, None).is_none());
}

#[test]
fn combines_only_published_values_and_uses_service_denominators() {
    let at = "2026-12-13T16:05:00Z".parse().unwrap();
    let mut facts = vec![];
    for id in 1..=20 {
        let mut fact = reading(id, id, at);
        if id <= 5 {
            active(&mut fact, 2000, "lte_rsrp", -90);
        } else {
            fact.band = 1;
            if id <= 15 {
                active(&mut fact, 9000, "lte_rsrp", -110);
            }
        }
        facts.push(fact);
    }
    let area = coverage(&facts);
    let f = Filters::new("Globe", None, None).unwrap();
    let summary = area.area_summary(f);
    assert_eq!(area.released_cells(f)[&facts[0].cell], summary);
    assert_eq!(summary.metrics.download_mbps.value, Some(5.5));
    assert_eq!(summary.metrics.download_mbps.count, Some(15));
    assert_eq!(summary.metrics.lte_rsrp_dbm.value, Some(-100.0));
    assert_eq!(summary.metrics.service.failure_percent.value, Some(25.0));
    assert_eq!(summary.metrics.service.failure_percent.count, Some(20));
    assert_eq!(summary.count_unit, "observations_across_slices");
    assert_eq!(summary.median_method, "median_of_visible_slice_medians");
}

#[test]
fn gaps_count_distinct_accounts_across_slices_within_cell_carrier_and_week() {
    let at = "2026-12-13T16:05:00Z".parse().unwrap();
    let mut facts: Vec<_> = (1..=4).map(|id| reading(id, id, at)).collect();
    let cell = facts[0].cell.clone();
    let mut repeat = reading(5, 1, at);
    repeat.band = 2;
    facts.push(repeat);
    facts.push(reading(6, 5, at + Duration::weeks(1)));
    let area = coverage(&facts);
    for carrier in ["Smart", "Globe"] {
        assert_eq!(area.gap_class(&cell, carrier), GapClass::UnderSampled);
    }
    let mut fifth = reading(7, 5, at);
    fifth.context = "unknown".into();
    facts.push(fifth);
    let area = coverage(&facts);
    assert_eq!(area.gap_class(&cell, "Globe"), GapClass::Sampled);
    let f = Filters::new("Globe", None, None).unwrap();
    assert_eq!(area.released_cells(f)[&cell].metrics, summarize(None));
}

mod support;

#[tokio::test]
async fn weekly_freeze_waits_alerts_once_and_never_replaces_quarantine() {
    use sagapps::modules::coverage::release::*;
    let db = support::database().await;
    let mut tx = db.begin().await.unwrap();
    let due = "2030-01-16T17:00:00Z".parse::<DateTime<Utc>>().unwrap();
    let start = due - Duration::hours(241);
    let week = manila_week(start);
    assert_eq!(
        freeze(&mut tx, week, due - Duration::seconds(1))
            .await
            .unwrap(),
        State::Early
    );
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO accounts(id,email,password_hash) VALUES ($1,$2,'fixture')")
        .bind(id)
        .bind(format!("{id}@example.test"))
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO installations(id,account_id,public_key) VALUES ($1,$1,$2)")
        .bind(id)
        .bind(vec![1u8; 33])
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO readings(id,account_id,installation_id,captured_at,received_at,cell,area,carrier,context,band,outcome,digest,payload,signature) VALUES ($1,$1,$1,$2,$2,'886875202bfffff','876875202ffffff','Globe','indoor',0,'outage','fixture','{}','x')").bind(id).bind(start).execute(&mut *tx).await.unwrap();
    for _ in 0..2 {
        assert_eq!(freeze(&mut tx, week, due).await.unwrap(), State::Delayed);
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM outbox_events WHERE topic='CoverageDelayed' AND business_key=$1"
        )
        .bind(week.to_string())
        .fetch_one(&mut *tx)
        .await
        .unwrap(),
        1
    );
    assert!(manifest(&mut tx, week).await.unwrap().is_none());
    sqlx::query("INSERT INTO decisions VALUES ($1,'expired','fixture',$2,1,$2)")
        .bind(id)
        .bind(due)
        .execute(&mut *tx)
        .await
        .unwrap();
    let late = due + Duration::minutes(1);
    let retries = due_weeks(&mut *tx, due + Duration::days(7)).await.unwrap();
    assert!(retries.contains(&week));
    assert!(retries.contains(&(week + Duration::days(7))));
    let mut previous = None;
    for order in [[1, 2, 3, 4, 5], [5, 3, 4, 2, 1]] {
        sqlx::query("SAVEPOINT rebuild")
            .execute(&mut *tx)
            .await
            .unwrap();
        for n in order {
            let key = Uuid::from_u128(n);
            sqlx::query("INSERT INTO readings(id,account_id,installation_id,captured_at,received_at,cell,area,carrier,context,band,outcome,digest,payload,signature)
             SELECT $1,account_id,installation_id,captured_at,received_at,cell,area,carrier,context,band,outcome,digest,payload,signature FROM readings WHERE id=$2")
             .bind(key).bind(id).execute(&mut *tx).await.unwrap();
            sqlx::query("INSERT INTO decisions VALUES ($1,'verified','fixture',$2,1,$2)")
                .bind(key)
                .bind(due)
                .execute(&mut *tx)
                .await
                .unwrap();
            sqlx::query("INSERT INTO verified_facts(reading_id,evidence_handle,account_id,digest,captured_at,decided_at,area,week,cell,carrier,band,context,consent_revision,policy_version,field_mask,service_available)
             SELECT id,id,id,digest,captured_at,$2,area,$3,cell,carrier,band,context,1,'pilot-v1',1,false FROM readings WHERE id=$1")
             .bind(key).bind(due).bind(week).execute(&mut *tx).await.unwrap();
        }
        freeze(&mut tx, week, late).await.unwrap();
        let digest = manifest(&mut tx, week).await.unwrap().unwrap().digest;
        if let Some(old) = previous {
            assert_eq!(digest, old);
        }
        previous = Some(digest);
        let view = released_area(&mut tx, week, "876875202ffffff")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            view.area_summary(Filters::new("Globe", None, None).unwrap())
                .metrics
                .service
                .failures,
            Some(5)
        );
        assert_eq!(
            view.gap_class("886875202bfffff", "Globe"),
            GapClass::Sampled
        );
        sqlx::query("ROLLBACK TO rebuild")
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    assert_eq!(freeze(&mut tx, week, late).await.unwrap(), State::Published);
    let first = manifest(&mut tx, week).await.unwrap().unwrap();
    assert!(first.delayed);
    assert_ne!(Some(first.digest.clone()), previous);
    assert!(
        released_area(&mut tx, week, "876875202ffffff")
            .await
            .unwrap()
            .is_some()
    );
    freeze(&mut tx, week, late + Duration::hours(1))
        .await
        .unwrap();
    assert_eq!(manifest(&mut tx, week).await.unwrap().unwrap(), first);
    quarantine(&mut tx, week).await.unwrap();
    assert_eq!(
        freeze(&mut tx, week, late).await.unwrap(),
        State::Quarantined
    );
    assert!(manifest(&mut tx, week).await.unwrap().is_none());
    assert!(
        released_area(&mut tx, week, "876875202ffffff")
            .await
            .unwrap()
            .is_none()
    );
    tx.rollback().await.unwrap();
}
