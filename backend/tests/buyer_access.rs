mod support;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use sagapps::{
    modules::buyer_access::{self, can_read, revenue},
    platform::{
        http,
        policy::{Clock, ManualClock},
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;

async fn call(app: &Router, path: &str, token: &str, data: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(if data.is_null() { "GET" } else { "POST" })
        .uri(format!("/v1{path}"))
        .header("authorization", format!("Bearer {token}"))
        .header("idempotency-key", Uuid::new_v4().to_string())
        .header("content-type", "application/json")
        .body(Body::from(data.to_string()))
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn user(db: &PgPool, role: &str) -> (Uuid, String) {
    let app = sagapps::application(db.clone());
    let email = format!("{}@example.test", Uuid::new_v4());
    let body = json!({"email":email,"password":"Synthetic login password!"});
    assert_eq!(call(&app, "/auth/register", "", body.clone()).await.0, 202);
    let code: String =
        sqlx::query_scalar("SELECT code FROM local_mail WHERE email=$1 AND purpose='verify'")
            .bind(&email)
            .fetch_one(db)
            .await
            .unwrap();
    assert_eq!(
        call(&app, "/auth/verify", "", json!({"email":email,"code":code}))
            .await
            .0,
        204
    );
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO role_grants(account_id,role)
         SELECT id,$2 FROM accounts WHERE email=$1 RETURNING account_id",
    )
    .bind(email)
    .bind(role)
    .fetch_one(db)
    .await
    .unwrap();
    let (status, data) = call(&app, "/auth/login", "", body).await;
    assert_eq!(status, 200);
    (id, data["access_token"].as_str().unwrap().to_owned())
}

struct Pilot {
    db: PgPool,
    app: Router,
    clock: Arc<ManualClock>,
    buyer: Uuid,
    token: String,
    area: String,
    week: NaiveDate,
}

impl Pilot {
    async fn new() -> Self {
        let db = support::database().await;
        let (buyer, token) = user(&db, "buyer").await;
        let clock = Arc::new(
            sagapps::platform::policy::SyntheticPilot::load(
                "synthetic",
                include_str!("../../fixtures/pilot.json"),
            )
            .unwrap()
            .clock(),
        );
        clock.set("2026-12-13T16:00:00Z".parse().unwrap());
        let app = http::api(buyer_access::routes_with_clock(clock.clone()).with_state(db.clone()));
        // Each database run owns a distinct synthetic area, even across retries.
        let area = loop {
            let candidate = h3o::LatLng::new(
                rand::random::<f64>() * 120.0 - 60.0,
                rand::random::<f64>() * 360.0 - 180.0,
            )
            .unwrap()
            .to_cell(h3o::Resolution::Seven)
            .to_string();
            let inserted = sqlx::query(
                "INSERT INTO sales_areas(area,enabled,policy_version)
                 VALUES ($1,true,'pilot-v1') ON CONFLICT DO NOTHING",
            )
            .bind(&candidate)
            .execute(&db)
            .await
            .unwrap();
            if inserted.rows_affected() == 1 {
                break candidate;
            }
        };
        let week = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        for n in 0..3 {
            sqlx::query(
                "INSERT INTO sales_catalog(area,week,released_at,enabled) VALUES ($1,$2,$3,true)",
            )
            .bind(&area)
            .bind(week - Duration::weeks(n))
            .bind(clock.now() - Duration::weeks(n))
            .execute(&db)
            .await
            .unwrap();
        }
        Self {
            db,
            app,
            clock,
            buyer,
            token,
            area,
            week,
        }
    }

    fn order(&self, sku: &str) -> Value {
        json!({"area":self.area,"week":self.week,"sku":sku})
    }

    async fn quote(&self, sku: &str) -> Value {
        let (status, q) = call(&self.app, "/orders", &self.token, self.order(sku)).await;
        assert!(status.is_success());
        assert_eq!(q["simulated"], true);
        assert_eq!(q["week"], self.week.to_string());
        assert_eq!(
            q["expires_at"]
                .as_str()
                .unwrap()
                .parse::<DateTime<Utc>>()
                .unwrap(),
            self.clock.now() + Duration::minutes(10)
        );
        q
    }

    async fn finish(&self, q: &Value, token: &str, result: &str) -> (StatusCode, Value) {
        let path = format!("/orders/{}/simulate", q["id"].as_str().unwrap());
        call(&self.app, &path, token, json!({"result":result})).await
    }

    async fn counts(&self) -> (i64, i64) {
        sqlx::query_as("SELECT count(g.id),count(e.id) FROM orders o
            LEFT JOIN entitlements g ON g.order_id=o.id LEFT JOIN revenue_events e ON e.order_id=o.id
            WHERE o.buyer_id=$1")
        .bind(self.buyer).fetch_one(&self.db).await.unwrap()
    }

    async fn readable(&self, week: NaiveDate) -> bool {
        can_read(&self.db, self.buyer, &self.area, week, self.clock.now())
            .await
            .unwrap()
            .is_some()
    }
}

#[tokio::test]
async fn catalog_and_server_prices_are_enforced_at_both_steps() {
    let p = Pilot::new().await;
    let (_, nonbuyer) = user(&p.db, "operator").await;
    let body = p.order("area-week");
    assert_eq!(
        call(&p.app, "/orders", &nonbuyer, body.clone()).await.0,
        403
    );
    for (field, value) in [
        ("centavos", json!(1)),
        ("area", json!("876875202ffffff")),
        ("sku", json!("other")),
        ("week", json!("2026-11-16")),
        ("week", json!("2026-11-23")),
        ("week", json!("2026-12-14")),
    ] {
        let mut invalid = body.clone();
        invalid[field] = value;
        assert!(
            call(&p.app, "/orders", &p.token, invalid)
                .await
                .0
                .is_client_error()
        );
    }
    let q = p.quote("area-week").await;
    assert_eq!(q["centavos"], 50000);
    let path = format!("/orders/{}/simulate", q["id"].as_str().unwrap());
    assert_eq!(
        call(
            &p.app,
            &path,
            &p.token,
            json!({"result":"success","centavos":1})
        )
        .await
        .0,
        400
    );
    sqlx::query("UPDATE sales_areas SET enabled=false WHERE area=$1")
        .bind(&p.area)
        .execute(&p.db)
        .await
        .unwrap();
    assert!(
        call(&p.app, "/orders", &p.token, body.clone())
            .await
            .0
            .is_client_error()
    );
    assert!(p.finish(&q, &p.token, "success").await.0.is_client_error());
    sqlx::query("UPDATE sales_areas SET enabled=true WHERE area=$1")
        .bind(&p.area)
        .execute(&p.db)
        .await
        .unwrap();
    let expired = p.quote("area-pass").await;
    assert_eq!(expired["centavos"], 200000);
    sqlx::query("UPDATE sales_catalog SET enabled=false WHERE area=$1 AND week=$2")
        .bind(&p.area)
        .bind(p.week)
        .execute(&p.db)
        .await
        .unwrap();
    assert!(p.finish(&q, &p.token, "success").await.0.is_client_error());
    assert!(
        call(&p.app, "/orders", &p.token, body)
            .await
            .0
            .is_client_error()
    );
    sqlx::query("UPDATE sales_catalog SET enabled=true WHERE area=$1")
        .bind(&p.area)
        .execute(&p.db)
        .await
        .unwrap();
    p.clock.set(p.clock.now() + Duration::minutes(10));
    assert!(
        p.finish(&expired, &p.token, "success")
            .await
            .0
            .is_client_error()
    );
    assert_eq!(p.counts().await, (0, 0));
}

#[tokio::test]
async fn concurrent_checkout_has_one_terminal_result_and_private_revenue() {
    let p = Pilot::new().await;
    let (_, foreign) = user(&p.db, "buyer").await;
    let q = p.quote("area-week").await;
    assert!(p.finish(&q, &foreign, "success").await.0.is_client_error());
    let failure = p.quote("area-week").await;
    assert_eq!(
        p.finish(&failure, &p.token, "failure").await.1["status"],
        "failed"
    );
    assert!(
        p.finish(&failure, &p.token, "success")
            .await
            .0
            .is_client_error()
    );
    assert_eq!(p.counts().await, (0, 0));
    let duplicate = p.quote("area-week").await;
    let (a, b) = tokio::join!(
        p.finish(&q, &p.token, "success"),
        p.finish(&q, &p.token, "success")
    );
    assert_eq!(a.0, 200);
    assert_eq!(a.1["status"], "confirmed");
    assert_eq!(a, b);
    assert_eq!(p.finish(&duplicate, &p.token, "success").await.0, 409);
    assert_eq!(p.counts().await, (1, 1));
    assert!(p.readable(p.week).await);
    assert!(!p.readable(p.week - Duration::weeks(1)).await);
    let event: Value = sqlx::query_scalar(
        "SELECT payload FROM outbox_events WHERE topic='RevenueRecorded' AND business_key=$1",
    )
    .bind(q["id"].as_str().unwrap())
    .fetch_one(&p.db)
    .await
    .unwrap();
    assert_eq!(event["order_id"], q["id"]);
    assert!(!event.to_string().contains(&p.buyer.to_string()));
    let id = event["event_id"].as_str().unwrap().parse().unwrap();
    let fact = revenue(&p.db, id).await.unwrap().unwrap();
    assert_eq!(serde_json::to_value(fact).unwrap(), event);
    assert!(
        sqlx::query("UPDATE revenue_events SET centavos=1 WHERE id=$1")
            .bind(id)
            .execute(&p.db)
            .await
            .is_err()
    );
    assert_eq!(revenue(&p.db, id).await.unwrap().unwrap().centavos, 50000);
    let (_, history) = call(&p.app, "/me/orders", &foreign, Value::Null).await;
    assert_eq!(history["orders"], json!([]));
    let (_, history) = call(&p.app, "/me/orders?limit=1", &p.token, Value::Null).await;
    assert_eq!(history["orders"].as_array().unwrap().len(), 1);
    assert!(history["next_cursor"].is_string());
}

#[tokio::test]
async fn pass_covers_released_area_only_and_expires_or_revokes_exclusively() {
    let p = Pilot::new().await;
    let mut stale = p.order("area-pass");
    stale["week"] = json!(p.week - Duration::weeks(1));
    assert!(
        call(&p.app, "/orders", &p.token, stale)
            .await
            .0
            .is_client_error()
    );
    let q = p.quote("area-pass").await;
    let (status, purchase) = p.finish(&q, &p.token, "success").await;
    assert_eq!(status, 200);
    assert!(p.readable(p.week - Duration::weeks(2)).await);
    assert!(!p.readable(p.week - Duration::weeks(3)).await);
    assert!(!p.readable(p.week + Duration::weeks(1)).await);
    assert!(
        can_read(&p.db, p.buyer, "876875202ffffff", p.week, p.clock.now())
            .await
            .unwrap()
            .is_none()
    );
    let path = format!(
        "/admin/entitlements/{}/revoke",
        purchase["entitlement_id"].as_str().unwrap()
    );
    let reason = json!({"reason":"operator test"});
    assert_eq!(call(&p.app, &path, &p.token, reason.clone()).await.0, 403);
    let (_, operator) = user(&p.db, "operator").await;
    let start = p.clock.now();
    p.clock
        .set(start + Duration::days(30) - Duration::seconds(1));
    assert!(p.readable(p.week).await);
    p.clock.set(start + Duration::days(30));
    assert!(!p.readable(p.week).await);
    p.clock.set(start + Duration::days(1));
    assert!(call(&p.app, &path, &operator, reason).await.0.is_success());
    assert!(!p.readable(p.week).await);
    assert_eq!(p.counts().await, (1, 1));
}
