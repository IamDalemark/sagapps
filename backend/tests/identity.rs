mod support;
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;
const PASSWORD: &str = "Local test passphrase!";

async fn post(app: &Router, path: &str, data: Value, status: u16) -> Value {
    let req = Request::post(format!("/v1/auth/{path}"))
        .header("content-type", "application/json")
        .body(Body::from(data.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(
        res.status(),
        StatusCode::from_u16(status).unwrap(),
        "{path}"
    );
    let bytes = to_bytes(res.into_body(), 8192).await.unwrap();
    if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    }
}

async fn register(db: &PgPool, app: &Router) -> (String, String) {
    let email = format!("{}@example.test", Uuid::new_v4());
    post(
        app,
        "register",
        json!({"email":format!(" {} ",email.to_uppercase()),"password":PASSWORD}),
        202,
    )
    .await;
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM accounts WHERE email=$1")
        .bind(&email)
        .fetch_one(db)
        .await
        .unwrap();
    assert!(hash.starts_with("$argon2id$"));
    let code: String =
        sqlx::query_scalar("SELECT code FROM local_mail WHERE email=$1 AND purpose='verify'")
            .bind(&email)
            .fetch_one(db)
            .await
            .unwrap();
    (email, code)
}

#[tokio::test]
async fn registration_normalizes_and_does_not_overwrite_verified_accounts() {
    let db = support::database().await;
    let app = sagapps::application(db.clone());
    let (email, code) = register(&db, &app).await;
    let body = json!({"email":email,"code":code});
    post(&app, "verify", body.clone(), 204).await;
    post(&app, "verify", body, 400).await;
    post(
        &app,
        "register",
        json!({"email":email,"password":"new passphrase here"}),
        202,
    )
    .await;
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM local_mail WHERE email=$1")
        .bind(&email)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(left, 0);
    post(
        &app,
        "register",
        json!({"email":email,"password":PASSWORD,"operator":true}),
        400,
    )
    .await;
}

#[tokio::test]
async fn five_misses_or_ten_minutes_retire_a_code() {
    let db = support::database().await;
    let app = sagapps::application(db.clone());
    let (email, code) = register(&db, &app).await;
    for _ in 0..5 {
        post(&app, "verify", json!({"email":email,"code":"wrong"}), 400).await;
    }
    post(&app, "verify", json!({"email":email,"code":code}), 400).await;
    let (email, code) = register(&db, &app).await;
    sqlx::query("UPDATE auth_codes SET expires_at=now() WHERE account_id=(SELECT id FROM accounts WHERE email=$1)").bind(&email).execute(&db).await.unwrap();
    post(&app, "verify", json!({"email":email,"code":code}), 400).await;
}
