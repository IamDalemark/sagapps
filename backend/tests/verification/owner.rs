use super::{
    Phone, TESTS, TestClock, drain,
    review::{request, token},
    support,
};
use axum::http::StatusCode;
use chrono::{Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

#[tokio::test]
async fn owner_decisions_are_private_and_stable_across_delivery_order() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    let left = Phone::new(&db).await;
    let right = Phone::new(&db).await;
    let left_token = token(&db, left.account).await;
    let right_token = token(&db, right.account).await;
    let captured = Utc::now() - Duration::minutes(30);
    let path = |reading| format!("/v1/me/decisions?reading_id={reading}");
    for reverse in [false, true] {
        let at = captured + Duration::minutes(i64::from(reverse));
        let (first, second, first_token, second_token) = if reverse {
            (&right, &left, &right_token, &left_token)
        } else {
            (&left, &right, &left_token, &right_token)
        };
        let (a, _) = first.accepted(&db, first.outage(at), at, true).await;
        let clock = TestClock(at + Duration::seconds(1));
        drain(&db, &clock).await;
        let (status, pending) = request(
            &db,
            "GET",
            &path(a),
            first_token,
            Uuid::new_v4(),
            Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(pending["state"], "pending");
        assert_eq!(pending["reason"], "awaiting_corroboration");
        assert_eq!(pending["eligible_fields"], json!([]));
        let (status, _) = request(
            &db,
            "GET",
            &path(a),
            second_token,
            Uuid::new_v4(),
            Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (b, _) = second.accepted(&db, second.outage(at), at, true).await;
        drain(&db, &clock).await;
        drain(&db, &clock).await;
        for (id, bearer) in [(a, first_token), (b, second_token)] {
            let (status, result) =
                request(&db, "GET", &path(id), bearer, Uuid::new_v4(), Value::Null).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(
                result,
                json!({
                    "reading_id":id,"state":"verified","reason":"independent_corroboration",
                    "deadline":pending["deadline"],"eligible_fields":["service_available"],
                })
            );
            let count: i64 =
                sqlx::query_scalar("SELECT count(*) FROM decisions WHERE reading_id=$1")
                    .bind(id)
                    .fetch_one(&db)
                    .await
                    .unwrap();
            assert_eq!(count, 1);
        }
        // Keep the two cohorts independent when reversing arrival order.
        sqlx::query("DELETE FROM readings WHERE id=ANY($1)")
            .bind([a, b])
            .execute(&db)
            .await
            .unwrap();
    }
    left.cleanup(&db).await;
    right.cleanup(&db).await;
}
