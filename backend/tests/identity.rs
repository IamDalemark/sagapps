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

async fn verified(db: &PgPool, app: &Router) -> String {
    let (email, code) = register(db, app).await;
    post(app, "verify", json!({"email":email,"code":code}), 204).await;
    email
}

async fn login(app: &Router, email: &str) -> Value {
    post(
        app,
        "login",
        json!({"email":email,"password":PASSWORD}),
        200,
    )
    .await
}

async fn me(app: &Router, tokens: &Value, status: u16) -> Value {
    let req = Request::get("/v1/me")
        .header(
            "authorization",
            format!("Bearer {}", tokens["access_token"].as_str().unwrap()),
        )
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status().as_u16(), status);
    serde_json::from_slice(&to_bytes(res.into_body(), 8192).await.unwrap()).unwrap()
}

#[tokio::test]
async fn replay_revokes_the_rotated_family_and_logout_is_idempotent() {
    let db = support::database().await;
    let app = sagapps::application(db.clone());
    let email = verified(&db, &app).await;
    let first = login(&app, &email).await;
    assert_eq!(me(&app, &first, 200).await["email"], email);
    let data = json!({"refresh_token":first["refresh_token"]});
    let second = post(&app, "refresh", data.clone(), 200).await;
    assert_ne!(first["access_token"], second["access_token"]);
    me(&app, &first, 401).await;
    me(&app, &second, 200).await;
    post(&app, "refresh", data, 401).await;
    me(&app, &second, 401).await;
    let other = login(&app, &email).await;
    for _ in 0..2 {
        post(
            &app,
            "logout",
            json!({"refresh_token":other["refresh_token"]}),
            204,
        )
        .await;
    }
    me(&app, &other, 401).await;
}

#[tokio::test]
async fn password_reset_revokes_existing_sessions() {
    let db = support::database().await;
    let app = sagapps::application(db.clone());
    let email = verified(&db, &app).await;
    let tokens = login(&app, &email).await;
    post(&app, "recover", json!({"email":email}), 202).await;
    let code: String =
        sqlx::query_scalar("SELECT code FROM local_mail WHERE email=$1 AND purpose='reset'")
            .bind(&email)
            .fetch_one(&db)
            .await
            .unwrap();
    let new_password = "This is a different password";
    post(
        &app,
        "reset",
        json!({"email":email,"code":code,"password":new_password}),
        204,
    )
    .await;
    me(&app, &tokens, 401).await;
    post(
        &app,
        "login",
        json!({"email":email,"password":PASSWORD}),
        401,
    )
    .await;
    post(
        &app,
        "login",
        json!({"email":email,"password":new_password}),
        200,
    )
    .await;
}

async fn action(
    app: &Router,
    token: &Value,
    method: &str,
    path: &str,
    key: &str,
    body: Value,
    status: u16,
) -> Value {
    let req = Request::builder()
        .method(method)
        .uri(format!("/v1{path}"))
        .header("content-type", "application/json")
        .header(
            "authorization",
            format!("Bearer {}", token["access_token"].as_str().unwrap()),
        )
        .header("idempotency-key", key)
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status().as_u16(), status, "{path}");
    let bytes = to_bytes(res.into_body(), 8192).await.unwrap();
    if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    }
}

#[tokio::test]
async fn only_a_seeded_operator_can_enroll_other_contributors() {
    let db = support::database().await;
    let app = sagapps::application(db.clone());
    let operator = login(&app, &verified(&db, &app).await).await;
    let other = login(&app, &verified(&db, &app).await).await;
    let owner = me(&app, &operator, 200).await["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let id = me(&app, &other, 200).await["id"].clone();
    let grant = json!({"account_id":id});
    action(
        &app,
        &other,
        "POST",
        "/admin/buyer-grants",
        "a",
        grant.clone(),
        403,
    )
    .await;
    sagapps::modules::identity::roles::seed(&db, owner)
        .await
        .unwrap();
    action(
        &app,
        &operator,
        "POST",
        "/admin/buyer-grants",
        "a",
        json!({"account_id":owner}),
        403,
    )
    .await;
    for _ in 0..2 {
        action(
            &app,
            &operator,
            "POST",
            "/admin/buyer-grants",
            "b",
            grant.clone(),
            200,
        )
        .await;
        action(
            &app,
            &operator,
            "POST",
            "/admin/pilot-enrollments",
            "c",
            grant.clone(),
            200,
        )
        .await;
    }
    let view = me(&app, &other, 200).await;
    assert_eq!(view["enrolled"], true);
    assert!(view["roles"].as_array().unwrap().contains(&json!("buyer")));
    let count:i64=sqlx::query_scalar("SELECT count(*) FROM operator_audit WHERE actor_id=$1 AND action IN ('grant.buyer','grant.pilot')").bind(owner).fetch_one(&db).await.unwrap();
    assert_eq!(count, 2);
}

#[tokio::test]
async fn slot_101_is_refused() {
    use sagapps::{modules::identity::roles::allocate, platform::idempotency::Error};
    let db = support::database().await;
    let mut tx = db.begin().await.unwrap();
    sqlx::query("CREATE TEMP TABLE pilot_enrollments (LIKE public.pilot_enrollments INCLUDING ALL) ON COMMIT DROP").execute(&mut *tx).await.unwrap();
    for _ in 0..100 {
        allocate(&mut tx, Uuid::new_v4()).await.unwrap();
    }
    assert!(matches!(
        allocate(&mut tx, Uuid::new_v4()).await,
        Err(Error::Conflict)
    ));
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn only_current_consents_on_bound_installations_are_valid() {
    let db = support::database().await;
    let app = sagapps::application(db.clone());
    let user = login(&app, &verified(&db, &app).await).await;
    let view = me(&app, &user, 200).await;
    assert_eq!(view["consent"]["manual"], false);
    let id: Uuid = serde_json::from_value(view["id"].clone()).unwrap();
    let enable = json!({"manual":true,"background":true,"probes":false,"revision":0,"policy_version":"pilot-v1"});
    action(
        &app,
        &user,
        "PUT",
        "/me/consents",
        "grant",
        enable.clone(),
        403,
    )
    .await;
    let mut tx = db.begin().await.unwrap();
    sagapps::modules::identity::roles::allocate(&mut tx, id)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let key = p256::SecretKey::random(&mut rand::rngs::OsRng);
    use p256::elliptic_curve::sec1::ToEncodedPoint;
    let body =
        json!({"public_key":hex::encode(key.public_key().to_encoded_point(true).as_bytes())});
    let installed = action(
        &app,
        &user,
        "POST",
        "/me/installations",
        "install",
        body.clone(),
        200,
    )
    .await;
    assert_eq!(
        installed,
        action(
            &app,
            &user,
            "POST",
            "/me/installations",
            "install",
            body,
            200
        )
        .await
    );
    let installation = serde_json::from_value(installed["installation_id"].clone()).unwrap();
    let first = action(
        &app,
        &user,
        "PUT",
        "/me/consents",
        "grant",
        enable.clone(),
        200,
    )
    .await;
    assert_eq!(first["revision"], 1);
    assert_eq!(
        first,
        action(
            &app,
            &user,
            "PUT",
            "/me/consents",
            "grant",
            enable.clone(),
            200
        )
        .await
    );
    use sagapps::modules::identity::consent::collection_grant;
    assert!(
        collection_grant(&db, id, installation, 1)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        collection_grant(&db, Uuid::new_v4(), installation, 1)
            .await
            .unwrap()
            .is_none()
    );
    action(
        &app,
        &user,
        "PUT",
        "/me/consents",
        "stale",
        enable.clone(),
        409,
    )
    .await;
    action(&app,&user,"PUT","/me/consents","pause",json!({"manual":false,"background":false,"probes":false,"revision":1,"policy_version":"pilot-v1"}),200).await;
    let mut again = enable;
    again["revision"] = json!(2);
    action(&app, &user, "PUT", "/me/consents", "resume", again, 200).await;
    assert!(
        collection_grant(&db, id, installation, 1)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        collection_grant(&db, id, installation, 3)
            .await
            .unwrap()
            .is_some()
    );
    let count:i64=sqlx::query_scalar("SELECT count(*) FROM outbox_events WHERE topic='ConsentChanged' AND payload->>'account_id'=$1").bind(id.to_string()).fetch_one(&db).await.unwrap();
    assert_eq!(count, 3);
    sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
}
