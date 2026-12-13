mod support;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use sagapps::modules::coverage::AreaCoverage;
use sagapps::modules::coverage::release::{State, freeze, quarantine};
use sagapps::modules::reports::comparison::{
    ReleaseInfo, ReportMetric, ReportParams, build_report,
};
use sagapps::modules::reports::csv::{escape_text_cell, render_csv};
use sagapps::modules::verification::VerifiedFact;
use sagapps::platform::policy::{ManualClock, SyntheticPilot, manila_band, manila_week};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::sync::Arc;
use tokio::sync::Mutex;
use tower::ServiceExt;
use uuid::Uuid;

static TESTS: Mutex<()> = Mutex::const_new(());

async fn reset(db: &PgPool) {
    sqlx::query(
        "TRUNCATE report_runs, entitlements, orders, sales_catalog, sales_areas,
         sampling_gaps, slice_metrics, coverage_releases,
         outbox_deliveries, outbox_events, verified_facts, decisions, readings
         RESTART IDENTITY CASCADE",
    )
    .execute(db)
    .await
    .unwrap();
}

fn test_clock(now: DateTime<Utc>) -> Arc<ManualClock> {
    let clock = Arc::new(
        SyntheticPilot::load("synthetic", include_str!("../../fixtures/pilot.json"))
            .unwrap()
            .clock(),
    );
    clock.set(now);
    clock
}

async fn login_user(db: &PgPool, roles: &[&str]) -> (Uuid, String) {
    let app = sagapps::application(db.clone());
    let email = format!("{}@example.test", Uuid::new_v4());
    let body = json!({"email":email,"password":"Synthetic login password!"});
    let register = Request::builder()
        .method("POST")
        .uri("/v1/auth/register")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    assert_eq!(app.clone().oneshot(register).await.unwrap().status(), 202);
    let code: String =
        sqlx::query_scalar("SELECT code FROM local_mail WHERE email=$1 AND purpose='verify'")
            .bind(&email)
            .fetch_one(db)
            .await
            .unwrap();
    let verify = Request::builder()
        .method("POST")
        .uri("/v1/auth/verify")
        .header("content-type", "application/json")
        .body(Body::from(json!({"email":email,"code":code}).to_string()))
        .unwrap();
    assert_eq!(app.clone().oneshot(verify).await.unwrap().status(), 204);
    let id: Uuid = sqlx::query_scalar("SELECT id FROM accounts WHERE email=$1")
        .bind(&email)
        .fetch_one(db)
        .await
        .unwrap();
    for role in roles {
        sqlx::query("INSERT INTO role_grants(account_id,role) VALUES ($1,$2)")
            .bind(id)
            .bind(role)
            .execute(db)
            .await
            .unwrap();
    }
    let login = Request::builder()
        .method("POST")
        .uri("/v1/auth/login")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.clone().oneshot(login).await.unwrap();
    assert_eq!(res.status(), 200);
    let bytes = to_bytes(res.into_body(), 65536).await.unwrap();
    let data: Value = serde_json::from_slice(&bytes).unwrap();
    (id, data["access_token"].as_str().unwrap().to_owned())
}

async fn api_call(
    app: &Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(format!("/v1{path}"));
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    if method == "POST" {
        builder = builder
            .header("idempotency-key", Uuid::new_v4().to_string())
            .header("content-type", "application/json");
    }
    let req = builder
        .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 65536).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn unique_pubkey(id: Uuid) -> Vec<u8> {
    std::iter::once(2u8)
        .chain(id.as_bytes().iter().copied())
        .chain(id.as_bytes().iter().copied())
        .take(33)
        .collect()
}

async fn seed_five_outages(db: &PgPool, cell: &str, carrier: &str, captured_at: DateTime<Utc>) {
    let area = "876875202ffffff";
    let band = manila_band(captured_at) as i16;
    let week = manila_week(captured_at);
    for _ in 0..5 {
        let reading_id = Uuid::new_v4();
        let account_id = Uuid::new_v4();
        let inst_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO accounts(id,email,password_hash,verified_at) VALUES ($1,$2,'fixture',now())",
        )
        .bind(account_id)
        .bind(format!("{account_id}@example.test"))
        .execute(db)
        .await
        .unwrap();
        sqlx::query("INSERT INTO installations(id,account_id,public_key) VALUES ($1,$2,$3)")
            .bind(inst_id)
            .bind(account_id)
            .bind(unique_pubkey(inst_id))
            .execute(db)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO readings(id,account_id,installation_id,captured_at,received_at,cell,area,carrier,context,band,outcome,digest,payload,signature)
             VALUES ($1,$2,$3,$4,$4,$5,$6,$7,'unknown',$8,'no_service',$9,'{}',$10)",
        )
        .bind(reading_id)
        .bind(account_id)
        .bind(inst_id)
        .bind(captured_at)
        .bind(cell)
        .bind(area)
        .bind(carrier)
        .bind(band)
        .bind(format!("{:064x}", reading_id.as_u128()))
        .bind(vec![0u8; 64])
        .execute(db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO decisions(reading_id,state,reason,deadline,revision,decided_at)
             VALUES ($1,'verified','independent_corroboration',$2,2,$3)",
        )
        .bind(reading_id)
        .bind(captured_at + Duration::hours(72))
        .bind(captured_at + Duration::minutes(5))
        .execute(db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO verified_facts(reading_id,evidence_handle,account_id,digest,captured_at,decided_at,
                area,week,cell,carrier,band,context,consent_revision,policy_version,field_mask,service_available)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'unknown',1,'pilot-v1',1,false)",
        )
        .bind(reading_id)
        .bind(Uuid::new_v4())
        .bind(account_id)
        .bind(format!("{:064x}", reading_id.as_u128()))
        .bind(captured_at)
        .bind(captured_at + Duration::minutes(5))
        .bind(area)
        .bind(week)
        .bind(cell)
        .bind(carrier)
        .bind(band)
        .execute(db)
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn operator_verifies_digest_and_empty_delayed_quarantined_releases_stay_unsellable() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    reset(&db).await;

    let (_, op_token) = login_user(&db, &["operator"]).await;
    let (_, buyer_token) = login_user(&db, &["buyer"]).await;

    let area = "876875202ffffff";
    sqlx::query("INSERT INTO sales_areas(area,enabled,policy_version) VALUES ($1,true,'pilot-v1')")
        .bind(area)
        .execute(&db)
        .await
        .unwrap();

    let empty_week = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
    let delayed_week = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
    let empty_due: DateTime<Utc> = "2026-12-09T17:00:00Z".parse().unwrap();
    let delayed_due: DateTime<Utc> = "2026-12-16T17:00:00Z".parse().unwrap();

    // Freeze empty_week with zero verified facts.
    {
        let mut tx = db.begin().await.unwrap();
        assert_eq!(
            freeze(&mut tx, empty_week, empty_due).await.unwrap(),
            State::Published
        );
        tx.commit().await.unwrap();
    }
    let empty_digest: String =
        sqlx::query_scalar("SELECT digest FROM coverage_releases WHERE week=$1")
            .bind(empty_week)
            .fetch_one(&db)
            .await
            .unwrap();

    // Seed delayed_week with a pending decision so freeze returns Delayed.
    let pending_acc = Uuid::new_v4();
    let pending_inst = Uuid::new_v4();
    let pending_reading = Uuid::new_v4();
    let cap_delayed: DateTime<Utc> = "2026-12-07T02:00:00Z".parse().unwrap();
    sqlx::query(
        "INSERT INTO accounts(id,email,password_hash,verified_at) VALUES ($1,$2,'fixture',now())",
    )
    .bind(pending_acc)
    .bind(format!("{pending_acc}@example.test"))
    .execute(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO installations(id,account_id,public_key) VALUES ($1,$2,$3)")
        .bind(pending_inst)
        .bind(pending_acc)
        .bind(unique_pubkey(pending_inst))
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO readings(id,account_id,installation_id,captured_at,received_at,cell,area,carrier,context,band,outcome,digest,payload,signature)
         VALUES ($1,$2,$3,$4,$4,'886875202bfffff',$5,'Globe','unknown',0,'no_service',$6,'{}',$7)",
    )
    .bind(pending_reading)
    .bind(pending_acc)
    .bind(pending_inst)
    .bind(cap_delayed)
    .bind(area)
    .bind(format!("{:064x}", pending_reading.as_u128()))
    .bind(vec![0u8; 64])
    .execute(&db)
    .await
    .unwrap();
    {
        let mut tx = db.begin().await.unwrap();
        assert_eq!(
            freeze(&mut tx, delayed_week, delayed_due).await.unwrap(),
            State::Delayed
        );
        tx.commit().await.unwrap();
    }

    let now: DateTime<Utc> = "2026-12-17T00:00:00Z".parse().unwrap();
    let clock = test_clock(now);
    let app = sagapps::platform::http::api(
        sagapps::modules::buyer_access::routes_with_clock(clock.clone())
            .merge(sagapps::modules::reports::routes_with_clock(clock.clone()))
            .with_state(db.clone()),
    );

    // Delayed release preview shows delayed and disables checkout.
    let (status, preview_delayed) = api_call(
        &app,
        "GET",
        &format!("/reports/preview?area={area}&week={delayed_week}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview_delayed["status"], "delayed");
    assert_eq!(preview_delayed["checkout_enabled"], false);

    // Empty release preview shows insufficient_evidence and cannot be approved for sale.
    let (status, preview_empty) = api_call(
        &app,
        "GET",
        &format!("/reports/preview?area={area}&week={empty_week}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview_empty["status"], "insufficient_evidence");
    assert_eq!(preview_empty["has_publishable_metrics"], false);
    assert_eq!(preview_empty["checkout_enabled"], false);

    let (status, _) = api_call(
        &app,
        "POST",
        "/admin/sales/catalog",
        Some(&op_token),
        Some(json!({"area":area,"week":empty_week,"expected_digest":empty_digest,"enabled":true})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Now resolve the delayed week with 5 corroborated outages and freeze a clean sellable week.
    let sellable_week = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    let sellable_cap: DateTime<Utc> = "2026-12-14T02:00:00Z".parse().unwrap();
    let sellable_due: DateTime<Utc> = "2026-12-23T17:00:00Z".parse().unwrap();
    seed_five_outages(&db, "886875202bfffff", "Globe", sellable_cap).await;
    clock.set(sellable_due);
    {
        let mut tx = db.begin().await.unwrap();
        assert_eq!(
            freeze(&mut tx, sellable_week, sellable_due).await.unwrap(),
            State::Published
        );
        tx.commit().await.unwrap();
    }
    let sellable_digest: String =
        sqlx::query_scalar("SELECT digest FROM coverage_releases WHERE week=$1")
            .bind(sellable_week)
            .fetch_one(&db)
            .await
            .unwrap();

    // Non-operator cannot approve; wrong digest fails.
    let (status, _) = api_call(
        &app,
        "POST",
        "/admin/sales/catalog",
        Some(&buyer_token),
        Some(json!({"area":area,"week":sellable_week,"expected_digest":sellable_digest,"enabled":true})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = api_call(
        &app,
        "POST",
        "/admin/sales/catalog",
        Some(&op_token),
        Some(json!({"area":area,"week":sellable_week,"expected_digest":"0xwrong","enabled":true})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Before approval, checkout is disabled in preview and quote fails.
    let (_, preview_before) = api_call(
        &app,
        "GET",
        &format!("/reports/preview?area={area}&week={sellable_week}"),
        None,
        None,
    )
    .await;
    assert_eq!(preview_before["has_publishable_metrics"], true);
    assert_eq!(preview_before["checkout_enabled"], false);

    // Operator approves with exact digest -> preview enables checkout & buyer can quote.
    let (status, approved) = api_call(
        &app,
        "POST",
        "/admin/sales/catalog",
        Some(&op_token),
        Some(json!({"area":area,"week":sellable_week,"expected_digest":sellable_digest,"enabled":true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(approved["enabled"], true);

    let (status, preview_ready) = api_call(
        &app,
        "GET",
        &format!("/reports/preview?area={area}&week={sellable_week}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview_ready["status"], "available");
    assert_eq!(preview_ready["checkout_enabled"], true);
    assert_eq!(preview_ready["publishable_cell_count"], 1);
    assert_eq!(preview_ready["release"]["digest"], sellable_digest);

    let (status, _) = api_call(
        &app,
        "POST",
        "/orders",
        Some(&buyer_token),
        Some(json!({"area":area,"week":sellable_week,"sku":"area-week"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Quarantining the release immediately blocks preview checkout and future sales.
    {
        let mut tx = db.begin().await.unwrap();
        quarantine(&mut tx, sellable_week).await.unwrap();
        tx.commit().await.unwrap();
    }
    let (status, preview_quarantined) = api_call(
        &app,
        "GET",
        &format!("/reports/preview?area={area}&week={sellable_week}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview_quarantined["status"], "quarantined");
    assert_eq!(preview_quarantined["checkout_enabled"], false);

    let (status, _) = api_call(
        &app,
        "POST",
        "/orders",
        Some(&buyer_token),
        Some(json!({"area":area,"week":sellable_week,"sku":"area-week"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

fn fixture_facts(raw: &Value) -> (String, NaiveDate, Vec<String>, Vec<VerifiedFact>) {
    let area = raw["area"].as_str().unwrap().to_owned();
    let week: NaiveDate = raw["week"].as_str().unwrap().parse().unwrap();
    let cells: Vec<String> = raw["configured_cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    let mut facts = Vec::new();
    let mut next_id = 1u128;
    let week_start: DateTime<Utc> =
        week.and_hms_opt(0, 0, 0).unwrap().and_utc() - Duration::hours(8);

    for slice in raw["slices"].as_array().unwrap() {
        let cell = slice["cell"].as_str().unwrap().to_owned();
        let carrier = slice["carrier"].as_str().unwrap().to_owned();
        let band = slice["band"].as_i64().unwrap() as i16;
        let context = slice["context"].as_str().unwrap().to_owned();
        let contributors = slice["contributors"].as_u64().unwrap() as usize;
        let captured_at = week_start + Duration::hours(band as i64 * 6 + 1);
        let available = slice["available"].as_array().unwrap();
        let dl = slice["download_kbps"].as_array().unwrap();
        let ul = slice["upload_kbps"].as_array().unwrap();
        let lat = slice["latency_ms"].as_array().unwrap();
        let sig_type = slice["signal_type"].as_str().map(str::to_owned);
        let sig_dbm = slice["signal_dbm"].as_array().unwrap();

        for (i, avail) in available.iter().enumerate().take(contributors) {
            let id = Uuid::from_u128(next_id);
            next_id += 1;
            let dl_v = dl.get(i).and_then(|v| v.as_i64());
            let ul_v = ul.get(i).and_then(|v| v.as_i64());
            let lat_v = lat.get(i).and_then(|v| v.as_i64()).map(|v| v as i32);
            let sig_v = sig_dbm.get(i).and_then(|v| v.as_i64()).map(|v| v as i16);
            let mut mask = 1i16;
            if dl_v.is_some() {
                mask |= 2;
            }
            if ul_v.is_some() {
                mask |= 4;
            }
            if lat_v.is_some() {
                mask |= 8;
            }
            if sig_v.is_some() {
                mask |= 16;
            }
            facts.push(VerifiedFact {
                reading_id: id,
                evidence_handle: id,
                account_id: Uuid::from_u128(10_000 + i as u128),
                digest: format!("{:064x}", id.as_u128()),
                captured_at,
                decided_at: captured_at + Duration::minutes(1),
                area: area.clone(),
                week,
                cell: cell.clone(),
                carrier: carrier.clone(),
                band,
                context: context.clone(),
                consent_revision: 1,
                policy_version: "pilot-v1".into(),
                field_mask: mask,
                service_available: avail.as_bool(),
                download_kbps: dl_v,
                upload_kbps: ul_v,
                latency_ms: lat_v,
                signal_type: sig_type.clone().filter(|_| sig_v.is_some()),
                signal_dbm: sig_v,
            });
        }
    }
    (area, week, cells, facts)
}

#[test]
fn compares_only_overlapping_visible_slices_and_peak_bands_with_counts_units_and_limitations() {
    let raw: Value = serde_json::from_str(include_str!("../../fixtures/report.json")).unwrap();
    let (area, week, cells, facts) = fixture_facts(&raw);
    let cell_refs: Vec<&str> = cells.iter().map(String::as_str).collect();
    let area_cov = AreaCoverage::build(&area, week, &cell_refs, &facts).unwrap();

    let release = ReleaseInfo {
        id: Uuid::from_u128(999),
        version: 1,
        method: "visible-slices-v1".into(),
        cutoff: "2026-12-23T16:00:00Z".parse().unwrap(),
        generated_at: "2026-12-23T17:00:00Z".parse().unwrap(),
        digest: "0xdeadbeef".into(),
        delayed: false,
    };
    let params = ReportParams::new(area.clone(), week, None, None, None, None).unwrap();
    let report = build_report(release, &area_cov, params);

    assert_eq!(report.configured_cell_count, 4);
    // DITO's 4-person slice in cell 4 is suppressed, so only 3 cells are publishable.
    assert_eq!(report.publishable_cell_count, 3);
    assert!(!report.limitations.is_empty());
    assert_eq!(report.dead_zones.len(), 1);
    assert_eq!(report.dead_zones[0].cell, "8868752023fffff");

    // Globe (cells 1-2) vs Smart (cells 2-3): download and service comparisons use ONLY cell 2 (8868752021fffff).
    let dl_cmp = report
        .carrier_comparisons
        .iter()
        .find(|c| {
            c.carrier_a == "Globe" && c.carrier_b == "Smart" && c.metric == ReportMetric::Download
        })
        .unwrap();
    assert!(dl_cmp.comparable);
    assert_eq!(dl_cmp.intersection_size, 1);
    assert_eq!(dl_cmp.overlapping_cells, vec!["8868752021fffff"]);
    assert_eq!(dl_cmp.carrier_a_value, Some(5.0));
    assert_eq!(dl_cmp.carrier_a_count, Some(5));
    assert_eq!(dl_cmp.carrier_b_value, Some(12.0));
    assert_eq!(dl_cmp.carrier_b_count, Some(5));
    assert_eq!(dl_cmp.unit, "Mbps");
    assert_eq!(dl_cmp.better_carrier.as_deref(), Some("Smart"));

    let svc_cmp = report
        .carrier_comparisons
        .iter()
        .find(|c| {
            c.carrier_a == "Globe" && c.carrier_b == "Smart" && c.metric == ReportMetric::Service
        })
        .unwrap();
    assert!(svc_cmp.comparable);
    assert_eq!(svc_cmp.intersection_size, 1);
    assert_eq!(svc_cmp.overlapping_cells, vec!["8868752021fffff"]);
    assert_eq!(svc_cmp.carrier_a_value, Some(0.0));
    assert_eq!(svc_cmp.carrier_a_count, Some(5));
    assert_eq!(svc_cmp.carrier_b_value, Some(20.0));
    assert_eq!(svc_cmp.carrier_b_count, Some(5));
    assert_eq!(svc_cmp.unit, "percent");
    assert_eq!(svc_cmp.better_carrier.as_deref(), Some("Globe"));

    // DITO (suppressed 4-person slice) vs Globe has zero intersection and no ranking.
    let dito_cmp = report
        .carrier_comparisons
        .iter()
        .find(|c| {
            c.carrier_a == "DITO" && c.carrier_b == "Globe" && c.metric == ReportMetric::Download
        })
        .unwrap();
    assert!(!dito_cmp.comparable);
    assert_eq!(dito_cmp.intersection_size, 0);
    assert_eq!(dito_cmp.status, "no_comparable_evidence");
    assert_eq!(dito_cmp.better_carrier, None);

    // Peak comparison for Globe in cell 2 (bands 0 and 2) exists; cell 1 (only band 0) does not.
    let globe_peak = report
        .peak_comparisons
        .iter()
        .find(|p| {
            p.cell == "8868752021fffff"
                && p.carrier == "Globe"
                && p.metric == ReportMetric::Download
        })
        .unwrap();
    assert_eq!(globe_peak.bands.len(), 2);
    assert_eq!(globe_peak.best_band, 0);
    assert_eq!(globe_peak.worst_band, 2);
    assert_eq!(globe_peak.unit, "Mbps");
    assert!(
        !report
            .peak_comparisons
            .iter()
            .any(|p| p.cell == "886875202bfffff")
    );
}

#[tokio::test]
async fn report_runs_recheck_owner_grant_scope_expiry_revocation_and_quarantine() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    reset(&db).await;

    let (_, op_token) = login_user(&db, &["operator"]).await;
    let (buyer_id, buyer_token) = login_user(&db, &["buyer"]).await;
    let (_, other_buyer_token) = login_user(&db, &["buyer"]).await;

    let area = "876875202ffffff";
    let other_area = "876875200ffffff";
    for a in [area, other_area] {
        sqlx::query(
            "INSERT INTO sales_areas(area,enabled,policy_version) VALUES ($1,true,'pilot-v1')",
        )
        .bind(a)
        .execute(&db)
        .await
        .unwrap();
    }

    let week1 = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    let week2 = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
    let cap1: DateTime<Utc> = "2026-12-14T02:00:00Z".parse().unwrap();
    let cap2: DateTime<Utc> = "2026-12-21T02:00:00Z".parse().unwrap();
    seed_five_outages(&db, "886875202bfffff", "Globe", cap1).await;
    seed_five_outages(&db, "886875202bfffff", "Smart", cap2).await;

    let release_due: DateTime<Utc> = "2026-12-31T17:00:00Z".parse().unwrap();
    {
        let mut tx = db.begin().await.unwrap();
        assert_eq!(
            freeze(&mut tx, week1, release_due).await.unwrap(),
            State::Published
        );
        assert_eq!(
            freeze(&mut tx, week2, release_due).await.unwrap(),
            State::Published
        );
        tx.commit().await.unwrap();
    }
    let clock = test_clock(release_due);
    let app = sagapps::platform::http::api(
        sagapps::modules::buyer_access::routes_with_clock(clock.clone())
            .merge(sagapps::modules::reports::routes_with_clock(clock.clone()))
            .with_state(db.clone()),
    );

    for week in [week1, week2] {
        let digest: String =
            sqlx::query_scalar("SELECT digest FROM coverage_releases WHERE week=$1")
                .bind(week)
                .fetch_one(&db)
                .await
                .unwrap();
        let (st, _) = api_call(
            &app,
            "POST",
            "/admin/sales/catalog",
            Some(&op_token),
            Some(json!({"area":area,"week":week,"expected_digest":digest,"enabled":true})),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
    }

    // Buyer purchases area-week for week1 only.
    let (st, quoted) = api_call(
        &app,
        "POST",
        "/orders",
        Some(&buyer_token),
        Some(json!({"area":area,"week":week1,"sku":"area-week"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let order_id = quoted["id"].as_str().unwrap();
    let (st, confirmed) = api_call(
        &app,
        "POST",
        &format!("/orders/{order_id}/simulate"),
        Some(&buyer_token),
        Some(json!({"result":"success"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let grant_id = confirmed["entitlement_id"].as_str().unwrap().to_owned();

    // Unauthenticated or wrong scope (week2 or other_area) or invalid filter fails.
    let (st, _) = api_call(
        &app,
        "POST",
        "/reports",
        None,
        Some(json!({"area":area,"week":week1})),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let (st, _) = api_call(
        &app,
        "POST",
        "/reports",
        Some(&buyer_token),
        Some(json!({"area":"886875202bfffff","week":week1})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let (st, _) = api_call(
        &app,
        "POST",
        "/reports",
        Some(&buyer_token),
        Some(json!({"area":area,"week":week2})),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    let (st, _) = api_call(
        &app,
        "POST",
        "/reports",
        Some(&buyer_token),
        Some(json!({"area":other_area,"week":week1})),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Authorized creation with explicit Idempotency-Key.
    let idem_key = Uuid::new_v4().to_string();
    let req = Request::builder()
        .method("POST")
        .uri("/v1/reports")
        .header("authorization", format!("Bearer {buyer_token}"))
        .header("idempotency-key", &idem_key)
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"area":area,"week":week1,"carriers":["Smart","Globe"]}).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(
        res.headers().get("cache-control").unwrap(),
        "private, no-store"
    );
    let bytes = to_bytes(res.into_body(), 65536).await.unwrap();
    let created: Value = serde_json::from_slice(&bytes).unwrap();
    let run_id = created["id"].as_str().unwrap().to_owned();
    assert_eq!(created["grant_id"], grant_id);
    assert_eq!(created["status"], "ready");
    assert_eq!(created["report"]["dead_zones"].as_array().unwrap().len(), 1);

    // Canonical request with reordered carriers returns the exact same logical run ID and digest.
    let (st, canonical_repeat) = api_call(
        &app,
        "POST",
        "/reports",
        Some(&buyer_token),
        Some(json!({"area":area,"week":week1,"carriers":["Globe","Smart"]})),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(canonical_repeat["id"], run_id);
    assert_eq!(canonical_repeat["digest"], created["digest"]);

    // Foreign buyer sees 404 with no content, and owner list hides it from foreign buyer.
    let (st, foreign_read) = api_call(
        &app,
        "GET",
        &format!("/reports/{run_id}"),
        Some(&other_buyer_token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert!(foreign_read.get("report").is_none());

    let (st, other_list) = api_call(&app, "GET", "/reports", Some(&other_buyer_token), None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(other_list["runs"].as_array().unwrap().is_empty());

    // Owner reads with private no-store header.
    let req = Request::builder()
        .method("GET")
        .uri(format!("/v1/reports/{run_id}"))
        .header("authorization", format!("Bearer {buyer_token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get("cache-control").unwrap(),
        "private, no-store"
    );

    // Quarantine week1 -> GET /reports/{run_id} AND replay of POST with same Idempotency-Key return 409 without content.
    {
        let mut tx = db.begin().await.unwrap();
        quarantine(&mut tx, week1).await.unwrap();
        tx.commit().await.unwrap();
    }
    let (st, quarantined_body) = api_call(
        &app,
        "GET",
        &format!("/reports/{run_id}"),
        Some(&buyer_token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert!(quarantined_body.get("report").is_none());

    let replay_req = Request::builder()
        .method("POST")
        .uri("/v1/reports")
        .header("authorization", format!("Bearer {buyer_token}"))
        .header("idempotency-key", &idem_key)
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"area":area,"week":week1,"carriers":["Smart","Globe"]}).to_string(),
        ))
        .unwrap();
    let replay_res = app.clone().oneshot(replay_req).await.unwrap();
    assert_eq!(replay_res.status(), StatusCode::CONFLICT);

    // Unquarantine week1 for revocation and expiry checks.
    sqlx::query("UPDATE coverage_releases SET quarantined=false WHERE week=$1")
        .bind(week1)
        .execute(&db)
        .await
        .unwrap();

    // Revoking entitlement immediately blocks read and replay.
    let (st, _) = api_call(
        &app,
        "POST",
        &format!("/admin/entitlements/{grant_id}/revoke"),
        Some(&op_token),
        Some(json!({"reason":"test revocation"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, revoked_body) = api_call(
        &app,
        "GET",
        &format!("/reports/{run_id}"),
        Some(&buyer_token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert!(revoked_body.get("report").is_none());

    let replay_after_revoke = Request::builder()
        .method("POST")
        .uri("/v1/reports")
        .header("authorization", format!("Bearer {buyer_token}"))
        .header("idempotency-key", &idem_key)
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"area":area,"week":week1,"carriers":["Smart","Globe"]}).to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone()
            .oneshot(replay_after_revoke)
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );

    // Unrevoke and advance past 30-day grant expiry -> read fails and removes expired run reference.
    sqlx::query("UPDATE entitlements SET revoked_at=NULL WHERE id=$1")
        .bind(Uuid::parse_str(&grant_id).unwrap())
        .execute(&db)
        .await
        .unwrap();
    clock.set(release_due + Duration::days(30));
    let (st, expired_body) = api_call(
        &app,
        "GET",
        &format!("/reports/{run_id}"),
        Some(&buyer_token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert!(expired_body.get("report").is_none());

    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM report_runs WHERE owner_id=$1")
        .bind(buyer_id)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(remaining, 0);
}

#[test]
fn csv_matches_golden_fixture_and_neutralizes_spreadsheet_formulas() {
    let raw: Value = serde_json::from_str(include_str!("../../fixtures/report.json")).unwrap();
    let (area, week, cells, facts) = fixture_facts(&raw);
    let cell_refs: Vec<&str> = cells.iter().map(String::as_str).collect();
    let area_cov = AreaCoverage::build(&area, week, &cell_refs, &facts).unwrap();
    let release = ReleaseInfo {
        id: Uuid::from_u128(999),
        version: 1,
        method: "visible-slices-v1".into(),
        cutoff: "2026-12-23T16:00:00Z".parse().unwrap(),
        generated_at: "2026-12-23T17:00:00Z".parse().unwrap(),
        digest: "0xdeadbeef".into(),
        delayed: false,
    };
    let params = ReportParams::new(area, week, None, None, None, None).unwrap();
    let report = build_report(release, &area_cov, params);
    let rendered = render_csv(&report);
    let expected = include_str!("../../fixtures/report.csv");
    assert_eq!(rendered, expected);
    assert_eq!(render_csv(&report), expected);

    assert_eq!(escape_text_cell("=CMD()"), "'=CMD()");
    assert_eq!(escape_text_cell(" +1+1"), "' +1+1");
    assert_eq!(escape_text_cell("-2+3"), "'-2+3");
    assert_eq!(escape_text_cell("@SUM(A1)"), "'@SUM(A1)");
    assert_eq!(escape_text_cell("\t=1"), "'\t=1");
    assert_eq!(escape_text_cell("a,b\"c"), "\"a,b\"\"c\"");
    assert_eq!(escape_text_cell("=1,2"), "\"'=1,2\"");
}

#[tokio::test]
async fn csv_download_is_reproducible_and_reauthorized_each_time() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    reset(&db).await;

    let (_, op_token) = login_user(&db, &["operator"]).await;
    let (_, buyer_token) = login_user(&db, &["buyer"]).await;
    let (_, other_buyer_token) = login_user(&db, &["buyer"]).await;

    let area = "876875202ffffff";
    sqlx::query("INSERT INTO sales_areas(area,enabled,policy_version) VALUES ($1,true,'pilot-v1')")
        .bind(area)
        .execute(&db)
        .await
        .unwrap();
    let week = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    let cap: DateTime<Utc> = "2026-12-14T02:00:00Z".parse().unwrap();
    seed_five_outages(&db, "886875202bfffff", "Globe", cap).await;
    let release_due: DateTime<Utc> = "2026-12-23T17:00:00Z".parse().unwrap();
    {
        let mut tx = db.begin().await.unwrap();
        assert_eq!(
            freeze(&mut tx, week, release_due).await.unwrap(),
            State::Published
        );
        tx.commit().await.unwrap();
    }
    let clock = test_clock(release_due);
    let app = sagapps::platform::http::api(
        sagapps::modules::buyer_access::routes_with_clock(clock.clone())
            .merge(sagapps::modules::reports::routes_with_clock(clock.clone()))
            .with_state(db.clone()),
    );
    let digest: String = sqlx::query_scalar("SELECT digest FROM coverage_releases WHERE week=$1")
        .bind(week)
        .fetch_one(&db)
        .await
        .unwrap();
    let (st, _) = api_call(
        &app,
        "POST",
        "/admin/sales/catalog",
        Some(&op_token),
        Some(json!({"area":area,"week":week,"expected_digest":digest,"enabled":true})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (_, quoted) = api_call(
        &app,
        "POST",
        "/orders",
        Some(&buyer_token),
        Some(json!({"area":area,"week":week,"sku":"area-week"})),
    )
    .await;
    let order_id = quoted["id"].as_str().unwrap();
    let (_, confirmed) = api_call(
        &app,
        "POST",
        &format!("/orders/{order_id}/simulate"),
        Some(&buyer_token),
        Some(json!({"result":"success"})),
    )
    .await;
    let grant_id = confirmed["entitlement_id"].as_str().unwrap().to_owned();

    let (st, created) = api_call(
        &app,
        "POST",
        "/reports",
        Some(&buyer_token),
        Some(json!({"area":area,"week":week})),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let run_id = created["id"].as_str().unwrap();

    let fetch_csv = |token: Option<&str>| {
        let app = app.clone();
        let uri = format!("/v1/reports/{run_id}/csv");
        let tok = token.map(str::to_owned);
        async move {
            let mut builder = Request::builder().method("GET").uri(&uri);
            if let Some(t) = tok {
                builder = builder.header("authorization", format!("Bearer {t}"));
            }
            let res = app
                .oneshot(builder.body(Body::empty()).unwrap())
                .await
                .unwrap();
            let status = res.status();
            let headers = res.headers().clone();
            let body = to_bytes(res.into_body(), 65536).await.unwrap();
            (status, headers, body)
        }
    };

    let (st1, h1, b1) = fetch_csv(Some(&buyer_token)).await;
    let (st2, _h2, b2) = fetch_csv(Some(&buyer_token)).await;
    assert_eq!(st1, StatusCode::OK);
    assert_eq!(st2, StatusCode::OK);
    assert_eq!(b1, b2);
    assert_eq!(h1.get("cache-control").unwrap(), "private, no-store");
    assert_eq!(h1.get("content-type").unwrap(), "text/csv; charset=utf-8");
    let text = std::str::from_utf8(&b1).unwrap();
    assert!(text.starts_with(
        "release_id,week_start,area,cell,carrier,band,context,metric,unit,value,sample_count,confidence,status\n"
    ));
    assert!(
        text.contains("service_failure_pct,percent,100.0,5,limited_evidence,observed_dead_zone")
    );
    assert!(text.contains("download_mbps,Mbps,,,insufficient_data,suppressed"));

    // Foreign buyer gets 404.
    let (st_foreign, _, b_foreign) = fetch_csv(Some(&other_buyer_token)).await;
    assert_eq!(st_foreign, StatusCode::NOT_FOUND);
    assert!(!String::from_utf8_lossy(&b_foreign).contains("service_failure_pct"));

    // Revoking entitlement blocks CSV download.
    let (st, _) = api_call(
        &app,
        "POST",
        &format!("/admin/entitlements/{grant_id}/revoke"),
        Some(&op_token),
        Some(json!({"reason":"revoke before csv"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st_revoked, _, b_revoked) = fetch_csv(Some(&buyer_token)).await;
    assert_eq!(st_revoked, StatusCode::FORBIDDEN);
    assert!(!String::from_utf8_lossy(&b_revoked).contains("service_failure_pct"));
}
