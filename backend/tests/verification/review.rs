use super::{Phone, TESTS, TestClock, drain, support};
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use chrono::{Duration, Utc};
use sagapps::modules::{
    identity::roles,
    verification::{area_week_on_hold, expire_due, verified_fact},
};
use serde_json::{Value, json};
use sha3::{Digest, Sha3_256};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

pub(super) async fn token(db: &PgPool, account: Uuid) -> String {
    let token = Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO sessions(id,account_id,family_id,authenticated_at,access_hash,refresh_hash)
         VALUES ($1,$2,$3,now(),$4,$5)",
    )
    .bind(Uuid::new_v4())
    .bind(account)
    .bind(Uuid::new_v4())
    .bind(Sha3_256::digest(token.as_bytes()).as_slice())
    .bind(Sha3_256::digest(Uuid::new_v4().as_bytes()).as_slice())
    .execute(db)
    .await
    .unwrap();
    token
}

pub(super) async fn request(
    db: &PgPool,
    method: &str,
    path: &str,
    token: &str,
    key: Uuid,
    body: Value,
) -> (StatusCode, Value) {
    let response = sagapps::application(db.clone())
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .header("idempotency-key", key.to_string())
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let data =
        serde_json::from_slice(&to_bytes(response.into_body(), 64000).await.unwrap()).unwrap();
    (status, data)
}

#[tokio::test]
async fn reviews_flags_with_revision_and_records_incidents_without_changing_facts() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    let owner = Phone::new(&db).await;
    let operator = Phone::new(&db).await;
    let ordinary = Phone::new(&db).await;
    roles::seed(&db, owner.account).await.unwrap();
    roles::seed(&db, operator.account).await.unwrap();
    let owner_token = token(&db, owner.account).await;
    let operator_token = token(&db, operator.account).await;
    let ordinary_token = token(&db, ordinary.account).await;
    let now = Utc::now();
    let (reading, _) = owner
        .accepted(&db, owner.measured(now, 4096, 1_000_000), now, true)
        .await;
    drain(&db, &TestClock(now)).await;

    let queue = "/v1/admin/reviews";
    let path = format!("{queue}/{reading}/decision");
    let action = |disposition, revision| {
        json!({
            "disposition": disposition, "expected_revision": revision, "reason": "checked independently"
        })
    };
    let (status, list) = request(
        &db,
        "GET",
        queue,
        &operator_token,
        Uuid::new_v4(),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let row = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["reading_id"] == json!(reading))
        .unwrap();
    assert_eq!(row["revision"], 1);
    assert!(row.get("account_id").is_none() && row.get("installation_id").is_none());
    let (_, own_queue) =
        request(&db, "GET", queue, &owner_token, Uuid::new_v4(), Value::Null).await;
    assert!(
        own_queue["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["reading_id"] != json!(reading))
    );

    for token in [&owner_token, &ordinary_token] {
        assert_eq!(
            request(
                &db,
                "POST",
                &path,
                token,
                Uuid::new_v4(),
                action("clear", 1)
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        request(
            &db,
            "POST",
            &path,
            &operator_token,
            Uuid::new_v4(),
            action("verify", 1)
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let key = Uuid::new_v4();
    let (status, cleared) =
        request(&db, "POST", &path, &operator_token, key, action("clear", 1)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cleared["state"], "pending");
    assert_eq!(cleared["revision"], 2);
    assert_eq!(
        request(&db, "POST", &path, &operator_token, key, action("clear", 1))
            .await
            .1,
        cleared
    );
    assert_eq!(
        request(
            &db,
            "POST",
            &path,
            &operator_token,
            Uuid::new_v4(),
            action("reject", 1)
        )
        .await
        .0,
        StatusCode::CONFLICT
    );

    let (independent, _) = ordinary
        .accepted(
            &db,
            ordinary.measured(now + Duration::seconds(1), 4096, 250),
            now + Duration::seconds(1),
            true,
        )
        .await;
    drain(&db, &TestClock(now + Duration::seconds(2))).await;
    assert!(verified_fact(&db, independent).await.unwrap().is_some());
    let fact = verified_fact(&db, reading).await.unwrap().unwrap();
    assert!(!area_week_on_hold(&db, &fact.area, fact.week).await.unwrap());
    let (status, incident) = request(
        &db,
        "POST",
        &path,
        &operator_token,
        Uuid::new_v4(),
        action("incident", 3),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(incident["notice"].as_str().unwrap().contains("paused"));
    assert!(area_week_on_hold(&db, &fact.area, fact.week).await.unwrap());
    let original = verified_fact(&db, reading).await.unwrap().unwrap();
    assert_eq!(
        (
            original.evidence_handle,
            original.digest,
            original.field_mask
        ),
        (fact.evidence_handle, fact.digest, fact.field_mask)
    );
    sqlx::query("DELETE FROM verification_incidents WHERE evidence_handle=$1")
        .bind(original.evidence_handle)
        .execute(&db)
        .await
        .unwrap();
    let next = now + Duration::minutes(3);
    let (another_flag, _) = owner
        .accepted(&db, owner.measured(next, 4096, 1_000_000), next, true)
        .await;
    drain(&db, &TestClock(next)).await;
    let reject_path = format!("{queue}/{another_flag}/decision");
    let (status, rejected) = request(
        &db,
        "POST",
        &reject_path,
        &operator_token,
        Uuid::new_v4(),
        action("reject", 1),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rejected["state"], "rejected");
    assert!(verified_fact(&db, another_flag).await.unwrap().is_none());
    for phone in [owner, operator, ordinary] {
        phone.cleanup(&db).await;
    }
}

#[tokio::test]
async fn expires_pending_and_flagged_at_the_deadline_with_one_history_revision() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    let owner = Phone::new(&db).await;
    let captured = Utc::now();
    let (pending, _) = owner
        .accepted(&db, owner.outage(captured), captured, true)
        .await;
    let (flagged, _) = owner
        .accepted(
            &db,
            owner.measured(captured, 4096, 1_000_000),
            captured,
            true,
        )
        .await;
    drain(&db, &TestClock(captured)).await;
    let deadline = captured + Duration::hours(72);
    expire_due(&db, &TestClock(deadline - Duration::seconds(1)))
        .await
        .unwrap();
    let before: Vec<String> =
        sqlx::query_scalar("SELECT state FROM decisions WHERE reading_id=ANY($1) ORDER BY state")
            .bind([pending, flagged])
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(before, ["flagged", "pending"]);
    expire_due(&db, &TestClock(deadline)).await.unwrap();
    expire_due(&db, &TestClock(deadline)).await.unwrap();
    let expired: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT state,reason,revision FROM decision_history WHERE reading_id=ANY($1) AND revision>1"
    ).bind([pending, flagged]).fetch_all(&db).await.unwrap();
    assert_eq!(
        expired,
        vec![("expired".into(), "deadline_elapsed".into(), 2); 2]
    );
    owner.cleanup(&db).await;
}
