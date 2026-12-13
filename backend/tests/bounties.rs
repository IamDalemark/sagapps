mod support;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use sagapps::modules::bounties::{
    BonusDisposition, OfferError, PublishOffer, bonus_disposition, candidates, exclude_cell,
    fund_budget, process_next, publish, release_due, routes_with_clock,
};
use sagapps::platform::{
    http, outbox,
    policy::{ManualClock, SyntheticPilot, manila_band, manila_week, parent_area},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::sync::Arc;
use tokio::sync::Mutex;
use tower::ServiceExt;
use uuid::Uuid;

static TESTS: Mutex<()> = Mutex::const_new(());

async fn reset(db: &PgPool) {
    sqlx::query(
        "TRUNCATE offer_matches, bonus_evaluations, bonus_reservations, offer_rosters,
         offers, bounty_exclusions, pilot_enrollments, sampling_gaps, slice_metrics,
         coverage_releases, outbox_deliveries, outbox_events, readings
         RESTART IDENTITY CASCADE",
    )
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE bounty_budgets SET funded_micro_sgp=0, reserved_micro_sgp=0, committed_micro_sgp=0
         WHERE id='pilot-v1'",
    )
    .execute(db)
    .await
    .unwrap();
}

async fn seed_account(db: &PgPool, enroll_slot: Option<i16>) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO accounts(id,email,password_hash,verified_at) VALUES ($1,$2,'fixture',now())",
    )
    .bind(id)
    .bind(format!("{id}@example.test"))
    .execute(db)
    .await
    .unwrap();
    if let Some(slot) = enroll_slot {
        sqlx::query("INSERT INTO pilot_enrollments(account_id,slot) VALUES ($1,$2)")
            .bind(id)
            .bind(slot)
            .execute(db)
            .await
            .unwrap();
    }
    id
}

#[tokio::test]
async fn rotates_least_recently_featured_cells_with_empty_baseline_and_excludes_unsafe_and_sampled()
{
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    reset(&db).await;
    let operator = seed_account(&db, None).await;
    let now: DateTime<Utc> = "2026-12-14T00:00:00Z".parse().unwrap();

    let mut tx = db.begin().await.unwrap();
    fund_budget(&mut tx, operator, 600_000_000, "pilot seed")
        .await
        .unwrap();
    let initial = candidates(&mut tx, now, None).await.unwrap();
    // 4 pilot cells * 3 carriers = 12 pairs, sorted by H3 index then carrier on empty baseline.
    assert_eq!(initial.len(), 12);
    assert_eq!(initial[0].cell, "8868752007fffff");
    assert_eq!(initial[0].carrier, "DITO");
    assert_eq!(initial[0].baseline_week, None);

    // Exclude an unsafe cell with a reason.
    exclude_cell(
        &mut tx,
        operator,
        "8868752007fffff",
        "Unsafe highway shoulder",
    )
    .await
    .unwrap();
    let err = publish(
        &mut tx,
        operator,
        PublishOffer::new("8868752007fffff", "Globe", now),
        now,
    )
    .await
    .unwrap_err();
    assert_eq!(err, OfferError::ExcludedCell);

    let after_exclude = candidates(&mut tx, now, None).await.unwrap();
    assert_eq!(after_exclude.len(), 9);
    assert_eq!(after_exclude[0].cell, "886875202bfffff");

    // Feature 886875202bfffff / DITO: rotation moves 886875202bfffff behind never-featured cells.
    publish(
        &mut tx,
        operator,
        PublishOffer::new("886875202bfffff", "DITO", now),
        now,
    )
    .await
    .unwrap();
    let rotated = candidates(&mut tx, now + Duration::hours(1), None)
        .await
        .unwrap();
    assert_eq!(rotated[0].cell, "8868752039fffff");
    assert_eq!(rotated.last().unwrap().cell, "886875202bfffff");

    // Insert a published coverage release where (8868752039fffff, Smart) is well-sampled.
    let week = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
    sqlx::query(
        "INSERT INTO coverage_releases(week,id,version,method,cutoff,generated_at,digest,delayed)
         VALUES ($1,$2,1,'visible-slices-v1',$3,$3,'0xabc',false)",
    )
    .bind(week)
    .bind(Uuid::new_v4())
    .bind(now)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO sampling_gaps(week,cell,carrier) VALUES ($1,'8868752039fffff','Smart')",
    )
    .bind(week)
    .execute(&mut *tx)
    .await
    .unwrap();

    let after_release = candidates(&mut tx, now + Duration::hours(2), Some(week))
        .await
        .unwrap();
    assert!(
        !after_release
            .iter()
            .any(|c| c.cell == "8868752039fffff" && c.carrier == "Smart")
    );
    let err = publish(
        &mut tx,
        operator,
        PublishOffer::new("8868752039fffff", "Smart", now + Duration::hours(2)),
        now + Duration::hours(2),
    )
    .await
    .unwrap_err();
    assert_eq!(err, OfferError::AlreadySampled);
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn freezes_terms_and_roster_blocks_overlaps_and_refuses_underfunded_offers() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    reset(&db).await;
    let operator = seed_account(&db, None).await;
    let mut enrolled = Vec::new();
    for slot in 1..=5 {
        enrolled.push(seed_account(&db, Some(slot)).await);
    }
    let now: DateTime<Utc> = "2026-12-14T00:00:00Z".parse().unwrap();

    // Underfunded pool (199_999_999 < 200_000_000 default ceiling) must fail.
    {
        let mut tx = db.begin().await.unwrap();
        fund_budget(&mut tx, operator, 199_999_999, "insufficient seed")
            .await
            .unwrap();
        let err = publish(
            &mut tx,
            operator,
            PublishOffer::new("886875202bfffff", "Globe", now),
            now,
        )
        .await
        .unwrap_err();
        assert_eq!(err, OfferError::Underfunded);
        tx.rollback().await.unwrap();
    }

    // Custom ceiling below roster_count * bonus (5 * 2 SGP = 10 SGP) must also fail.
    {
        let mut tx = db.begin().await.unwrap();
        fund_budget(&mut tx, operator, 200_000_000, "full seed")
            .await
            .unwrap();
        let mut offer = PublishOffer::new("886875202bfffff", "Globe", now);
        offer.funding_ceiling_micro_sgp = Some(9_999_999);
        let err = publish(&mut tx, operator, offer, now).await.unwrap_err();
        assert_eq!(err, OfferError::Underfunded);
        tx.rollback().await.unwrap();
    }

    // Fund 200 SGP and publish: terms and 5-member roster freeze at opening.
    let offer = {
        let mut tx = db.begin().await.unwrap();
        fund_budget(&mut tx, operator, 200_000_000, "offer 1 funding")
            .await
            .unwrap();
        let created = publish(
            &mut tx,
            operator,
            PublishOffer::new("886875202bfffff", "Globe", now),
            now,
        )
        .await
        .unwrap();
        assert_eq!(created.bonus_micro_sgp, 2_000_000);
        assert_eq!(created.funding_ceiling_micro_sgp, 200_000_000);
        assert_eq!(created.starts_at, now);
        assert_eq!(created.ends_at, now + Duration::days(7));
        assert_eq!(created.policy_version, "pilot-v1");
        assert_eq!(created.roster_count, 5);
        tx.commit().await.unwrap();
        created
    };

    // Enroll a 6th contributor after opening: frozen roster must remain 5.
    let late_joiner = seed_account(&db, Some(6)).await;
    let roster_accounts: Vec<Uuid> =
        sqlx::query_scalar("SELECT account_id FROM offer_rosters WHERE offer_id=$1 ORDER BY slot")
            .bind(offer.id)
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(roster_accounts, enrolled);
    assert!(!roster_accounts.contains(&late_joiner));

    // Overlapping offer for same cell+carrier must be blocked; exhausted budget also blocks new offers.
    {
        let mut tx = db.begin().await.unwrap();
        let err = publish(
            &mut tx,
            operator,
            PublishOffer::new("886875202bfffff", "Globe", now + Duration::days(1)),
            now + Duration::days(1),
        )
        .await
        .unwrap_err();
        assert_eq!(err, OfferError::Overlap);

        let err = publish(
            &mut tx,
            operator,
            PublishOffer::new("886875202bfffff", "Smart", now + Duration::days(1)),
            now + Duration::days(1),
        )
        .await
        .unwrap_err();
        assert_eq!(err, OfferError::Underfunded);

        fund_budget(&mut tx, operator, 200_000_000, "offer 2 funding")
            .await
            .unwrap();
        // Same cell, different carrier succeeds; same carrier starting exactly at ends_at succeeds.
        publish(
            &mut tx,
            operator,
            PublishOffer::new("886875202bfffff", "Smart", now + Duration::days(1)),
            now + Duration::days(1),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }
}

async fn seed_verified_reading(
    db: &PgPool,
    account_id: Uuid,
    cell: &str,
    carrier: &str,
    captured_at: DateTime<Utc>,
    received_at: DateTime<Utc>,
    decided_at: DateTime<Utc>,
) -> Uuid {
    let reading_id = Uuid::new_v4();
    let installation_id = Uuid::new_v4();
    let area = parent_area(cell.parse().unwrap()).unwrap().to_string();
    let band = manila_band(captured_at) as i16;
    let week = manila_week(captured_at);
    let mut tx = db.begin().await.unwrap();
    let pubkey: Vec<u8> = std::iter::once(2u8)
        .chain(installation_id.as_bytes().iter().copied())
        .chain(installation_id.as_bytes().iter().copied())
        .take(33)
        .collect();
    sqlx::query("INSERT INTO installations(id,account_id,public_key) VALUES ($1,$2,$3)")
        .bind(installation_id)
        .bind(account_id)
        .bind(pubkey)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO readings(id,account_id,installation_id,captured_at,received_at,cell,area,carrier,context,band,outcome,digest,payload,signature)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'unknown',$9,'no_service',$10,$11,$12)",
    )
    .bind(reading_id)
    .bind(account_id)
    .bind(installation_id)
    .bind(captured_at)
    .bind(received_at)
    .bind(cell)
    .bind(&area)
    .bind(carrier)
    .bind(band)
    .bind(format!("{:064x}", reading_id.as_u128()))
    .bind(json!({"reading_id":reading_id}))
    .bind(vec![0u8; 64])
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO decisions(reading_id,state,reason,deadline,revision,decided_at)
         VALUES ($1,'verified','independent_corroboration',$2,2,$3)",
    )
    .bind(reading_id)
    .bind(captured_at + Duration::hours(72))
    .bind(decided_at)
    .execute(&mut *tx)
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
    .bind(decided_at)
    .bind(&area)
    .bind(week)
    .bind(cell)
    .bind(carrier)
    .bind(band)
    .execute(&mut *tx)
    .await
    .unwrap();
    outbox::publish(
        &mut tx,
        "ReadingVerified",
        &reading_id.to_string(),
        &json!({"version":1,"reading_id":reading_id}),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    reading_id
}

#[tokio::test]
async fn late_upload_earns_original_bonus_and_capture_at_close_does_not() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    reset(&db).await;
    let operator = seed_account(&db, None).await;
    let alice = seed_account(&db, Some(1)).await;
    let bob = seed_account(&db, Some(2)).await;
    let outsider = seed_account(&db, None).await;
    let starts_at: DateTime<Utc> = "2026-12-14T00:00:00Z".parse().unwrap();

    let offer = {
        let mut tx = db.begin().await.unwrap();
        fund_budget(&mut tx, operator, 200_000_000, "e4 funding")
            .await
            .unwrap();
        let created = publish(
            &mut tx,
            operator,
            PublishOffer::new("886875202bfffff", "Globe", starts_at),
            starts_at,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        created
    };

    // Alice captures 1 second before close, uploads 47h later, verified 48h after capture.
    let alice_cap = offer.ends_at - Duration::seconds(1);
    let alice_reading = seed_verified_reading(
        &db,
        alice,
        "886875202bfffff",
        "Globe",
        alice_cap,
        alice_cap + Duration::hours(47),
        alice_cap + Duration::hours(48),
    )
    .await;
    assert_eq!(
        bonus_disposition(&db, alice_reading).await.unwrap(),
        BonusDisposition::Pending
    );

    // Bob captures exactly at close (exclusive end) -> no bonus.
    let bob_reading = seed_verified_reading(
        &db,
        bob,
        "886875202bfffff",
        "Globe",
        offer.ends_at,
        offer.ends_at + Duration::minutes(1),
        offer.ends_at + Duration::minutes(5),
    )
    .await;

    // Non-roster contributor captures inside window -> no bonus.
    let outsider_reading = seed_verified_reading(
        &db,
        outsider,
        "886875202bfffff",
        "Globe",
        starts_at + Duration::hours(1),
        starts_at + Duration::hours(1),
        starts_at + Duration::hours(2),
    )
    .await;

    while process_next(&db).await.unwrap() {}

    assert_eq!(
        bonus_disposition(&db, alice_reading).await.unwrap(),
        BonusDisposition::Matched {
            offer_id: offer.id,
            amount_micro_sgp: 2_000_000,
            policy_version: "pilot-v1".into(),
            forfeited: false,
        }
    );
    assert!(matches!(
        bonus_disposition(&db, bob_reading).await.unwrap(),
        BonusDisposition::None { .. }
    ));
    assert!(matches!(
        bonus_disposition(&db, outsider_reading).await.unwrap(),
        BonusDisposition::None { .. }
    ));

    // BonusEvaluated emitted for all 3 verified readings, including zero outcomes.
    for (id, expected_outcome, expected_amount) in [
        (alice_reading, "matched", 2_000_000i64),
        (bob_reading, "none", 0),
        (outsider_reading, "none", 0),
    ] {
        let payload: Value = sqlx::query_scalar(
            "SELECT payload FROM outbox_events WHERE topic='BonusEvaluated' AND business_key=$1",
        )
        .bind(id.to_string())
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(payload["outcome"], expected_outcome);
        assert_eq!(payload["amount_micro_sgp"], expected_amount);
    }
}

#[tokio::test]
async fn concurrent_matches_create_one_slot_per_owner_and_offer_and_replay_is_idempotent() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    reset(&db).await;
    let operator = seed_account(&db, None).await;
    let alice = seed_account(&db, Some(1)).await;
    let starts_at: DateTime<Utc> = "2026-12-14T00:00:00Z".parse().unwrap();

    let offer = {
        let mut tx = db.begin().await.unwrap();
        fund_budget(&mut tx, operator, 200_000_000, "concurrency seed")
            .await
            .unwrap();
        let created = publish(
            &mut tx,
            operator,
            PublishOffer::new("886875202bfffff", "Globe", starts_at),
            starts_at,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        created
    };

    let first = seed_verified_reading(
        &db,
        alice,
        "886875202bfffff",
        "Globe",
        starts_at + Duration::hours(1),
        starts_at + Duration::hours(1),
        starts_at + Duration::hours(2),
    )
    .await;
    let second = seed_verified_reading(
        &db,
        alice,
        "886875202bfffff",
        "Globe",
        starts_at + Duration::hours(2),
        starts_at + Duration::hours(2),
        starts_at + Duration::hours(3),
    )
    .await;

    let (r1, r2) = tokio::join!(process_next(&db), process_next(&db));
    assert!(r1.unwrap() && r2.unwrap());

    let match_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM offer_matches WHERE offer_id=$1 AND account_id=$2",
    )
    .bind(offer.id)
    .bind(alice)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(match_count, 1);

    let matched_total: i64 =
        sqlx::query_scalar("SELECT matched_micro_sgp FROM bonus_reservations WHERE offer_id=$1")
            .bind(offer.id)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(matched_total, 2_000_000);

    let d1 = bonus_disposition(&db, first).await.unwrap();
    let d2 = bonus_disposition(&db, second).await.unwrap();
    assert!(
        matches!(d1, BonusDisposition::Matched { .. })
            ^ matches!(d2, BonusDisposition::Matched { .. })
    );

    // Replaying delivery for the matched reading preserves the single match and reservation total.
    sqlx::query(
        "UPDATE outbox_deliveries SET completed_at=NULL, available_at=clock_timestamp()
         WHERE consumer='bounties'",
    )
    .execute(&db)
    .await
    .unwrap();
    while process_next(&db).await.unwrap() {}

    let matched_after_replay: i64 =
        sqlx::query_scalar("SELECT matched_micro_sgp FROM bonus_reservations WHERE offer_id=$1")
            .bind(offer.id)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(matched_after_replay, 2_000_000);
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

async fn login_user(db: &PgPool, role: Option<&str>) -> (Uuid, String) {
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
    if let Some(role) = role {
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

#[tokio::test]
async fn public_offers_reveal_no_roster_and_personal_eligibility_is_owner_only() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    reset(&db).await;
    let (_op_id, op_token) = login_user(&db, Some("operator")).await;
    let (alice, alice_token) = login_user(&db, None).await;
    let (bob, bob_token) = login_user(&db, None).await;
    let (_charlie, charlie_token) = login_user(&db, None).await;
    for (slot, id) in [(1i16, alice), (2, bob)] {
        sqlx::query("INSERT INTO pilot_enrollments(account_id,slot) VALUES ($1,$2)")
            .bind(id)
            .bind(slot)
            .execute(&db)
            .await
            .unwrap();
    }

    let now: DateTime<Utc> = "2026-12-14T00:00:00Z".parse().unwrap();
    let clock = test_clock(now);
    let app = http::api(routes_with_clock(clock).with_state(db.clone()));

    let (status, _) = api_call(
        &app,
        "POST",
        "/admin/bounties/budget",
        Some(&alice_token),
        Some(json!({"amount_micro_sgp":200_000_000,"reason":"unauthorized"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = api_call(
        &app,
        "POST",
        "/admin/bounties/budget",
        Some(&op_token),
        Some(json!({"amount_micro_sgp":200_000_000,"reason":"pilot seed"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, created) = api_call(
        &app,
        "POST",
        "/admin/bounties",
        Some(&op_token),
        Some(json!({"cell":"886875202bfffff","carrier":"Globe"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let offer_id: Uuid = created["id"].as_str().unwrap().parse().unwrap();

    let (status, public_list) =
        api_call(&app, "GET", "/bounties?area=876875202ffffff", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let items = public_list["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["bonus_sgp"], "2.000000");
    assert_eq!(items[0]["base_sgp"], "1.000000");
    let raw = public_list.to_string();
    assert!(!raw.contains(&alice.to_string()));
    assert!(!raw.contains(&bob.to_string()));
    assert!(items[0].get("roster").is_none());
    assert!(items[0].get("roster_count").is_none());

    let (status, _) = api_call(&app, "GET", &format!("/me/bounties/{offer_id}"), None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, alice_elig) = api_call(
        &app,
        "GET",
        &format!("/me/bounties/{offer_id}"),
        Some(&alice_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(alice_elig["eligible_for_bonus"], true);
    assert_eq!(alice_elig["eligibility"], "bonus_eligible");

    let (status, charlie_elig) = api_call(
        &app,
        "GET",
        &format!("/me/bounties/{offer_id}"),
        Some(&charlie_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(charlie_elig["eligible_for_bonus"], false);
    assert_eq!(charlie_elig["eligibility"], "base_only");

    let r_alice = seed_verified_reading(
        &db,
        alice,
        "886875202bfffff",
        "Globe",
        now + Duration::minutes(10),
        now + Duration::minutes(11),
        now + Duration::minutes(12),
    )
    .await;
    assert!(process_next(&db).await.unwrap());

    let (_, alice_after) = api_call(
        &app,
        "GET",
        &format!("/me/bounties/{offer_id}"),
        Some(&alice_token),
        None,
    )
    .await;
    assert_eq!(alice_after["eligible_for_bonus"], false);
    assert_eq!(alice_after["eligibility"], "already_matched");
    assert_eq!(alice_after["matched_reading_id"], r_alice.to_string());

    let (_, bob_after) = api_call(
        &app,
        "GET",
        &format!("/me/bounties/{offer_id}"),
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(bob_after["eligible_for_bonus"], true);
    assert!(!bob_after.to_string().contains(&alice.to_string()));
    assert!(!bob_after.to_string().contains(&r_alice.to_string()));
}

#[tokio::test]
async fn safety_closure_protects_prior_captures_and_releases_only_after_72h_and_consumed_decisions()
{
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    reset(&db).await;
    let (_op_id, op_token) = login_user(&db, Some("operator")).await;
    let (alice, _) = login_user(&db, None).await;
    let (bob, _) = login_user(&db, None).await;
    for (slot, id) in [(1i16, alice), (2, bob)] {
        sqlx::query("INSERT INTO pilot_enrollments(account_id,slot) VALUES ($1,$2)")
            .bind(id)
            .bind(slot)
            .execute(&db)
            .await
            .unwrap();
    }

    let starts_at: DateTime<Utc> = "2026-12-14T00:00:00Z".parse().unwrap();
    let clock = test_clock(starts_at);
    let app = http::api(routes_with_clock(clock.clone()).with_state(db.clone()));

    api_call(
        &app,
        "POST",
        "/admin/bounties/budget",
        Some(&op_token),
        Some(json!({"amount_micro_sgp":200_000_000,"reason":"safety test seed"})),
    )
    .await;
    let (_, created) = api_call(
        &app,
        "POST",
        "/admin/bounties",
        Some(&op_token),
        Some(json!({"cell":"886875202bfffff","carrier":"Globe"})),
    )
    .await;
    let offer_id: Uuid = created["id"].as_str().unwrap().parse().unwrap();

    let prior_cap = starts_at + Duration::hours(1);
    let close_at = starts_at + Duration::hours(2);
    clock.set(close_at);

    let (status, _) = api_call(
        &app,
        "POST",
        &format!("/admin/bounties/{offer_id}/close"),
        Some(&op_token),
        Some(json!({"reason":"Road construction blocked cell access"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (_, public_list) =
        api_call(&app, "GET", "/bounties?area=876875202ffffff", None, None).await;
    assert!(public_list["items"].as_array().unwrap().is_empty());

    let r_alice = seed_verified_reading(
        &db,
        alice,
        "886875202bfffff",
        "Globe",
        prior_cap,
        prior_cap + Duration::hours(3),
        prior_cap + Duration::hours(4),
    )
    .await;
    let r_bob = seed_verified_reading(
        &db,
        bob,
        "886875202bfffff",
        "Globe",
        close_at,
        close_at + Duration::minutes(1),
        close_at + Duration::minutes(2),
    )
    .await;

    let pending_id = Uuid::new_v4();
    let inst = Uuid::new_v4();
    sqlx::query("INSERT INTO installations(id,account_id,public_key) VALUES ($1,$2,$3)")
        .bind(inst)
        .bind(bob)
        .bind(vec![2u8; 33])
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO readings(id,account_id,installation_id,captured_at,received_at,cell,area,carrier,context,band,outcome,digest,payload,signature)
         VALUES ($1,$2,$3,$4,$4,'886875202bfffff','876875202ffffff','Smart','unknown',0,'no_service',$5,'{}',$6)",
    )
    .bind(pending_id)
    .bind(bob)
    .bind(inst)
    .bind(prior_cap)
    .bind(format!("{:064x}", pending_id.as_u128()))
    .bind(vec![0u8; 64])
    .execute(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO decisions(reading_id,state,reason,deadline,revision,decided_at)
         VALUES ($1,'pending','awaiting_corroboration',$2,1,$3)",
    )
    .bind(pending_id)
    .bind(prior_cap + Duration::hours(72))
    .bind(prior_cap)
    .execute(&db)
    .await
    .unwrap();

    {
        let mut tx = db.begin().await.unwrap();
        assert!(
            release_due(&mut tx, close_at + Duration::hours(72))
                .await
                .unwrap()
                .is_empty()
        );
        tx.commit().await.unwrap();
    }

    while process_next(&db).await.unwrap() {}
    assert!(matches!(
        bonus_disposition(&db, r_alice).await.unwrap(),
        BonusDisposition::Matched {
            amount_micro_sgp: 2_000_000,
            ..
        }
    ));
    assert!(matches!(
        bonus_disposition(&db, r_bob).await.unwrap(),
        BonusDisposition::None { .. }
    ));

    {
        let mut tx = db.begin().await.unwrap();
        assert!(
            release_due(&mut tx, close_at + Duration::hours(72))
                .await
                .unwrap()
                .is_empty()
        );
        tx.commit().await.unwrap();
    }

    sqlx::query("UPDATE decisions SET state='expired' WHERE reading_id=$1")
        .bind(pending_id)
        .execute(&db)
        .await
        .unwrap();
    {
        let mut tx = db.begin().await.unwrap();
        assert!(
            release_due(
                &mut tx,
                close_at + Duration::hours(72) - Duration::seconds(1)
            )
            .await
            .unwrap()
            .is_empty()
        );
        let released = release_due(&mut tx, close_at + Duration::hours(72))
            .await
            .unwrap();
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].offer_id, offer_id);
        assert_eq!(released[0].released_micro_sgp, 198_000_000);
        tx.commit().await.unwrap();
    }

    let (reserved, committed): (i64, i64) = sqlx::query_as(
        "SELECT reserved_micro_sgp, committed_micro_sgp FROM bounty_budgets WHERE id='pilot-v1'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(reserved, 0);
    assert_eq!(committed, 2_000_000);
}
