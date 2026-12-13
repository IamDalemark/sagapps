mod support;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use sagapps::modules::coverage::release::{State, freeze, quarantine};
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
        "TRUNCATE entitlements, orders, sales_catalog, sales_areas,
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
