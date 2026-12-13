mod support;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use k256::ecdsa::SigningKey;
use serde_json::{Value, json};
use sha3::{Digest, Keccak256};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

async fn call(app: &Router, path: &str, token: &str, body: Value) -> (StatusCode, Value) {
    let method = if path == "/me/wallet" {
        "DELETE"
    } else {
        "POST"
    };
    let req = Request::builder()
        .method(method)
        .uri(format!("/v1{path}"))
        .header("authorization", format!("Bearer {token}"))
        .header("idempotency-key", Uuid::new_v4().to_string())
        .header("content-type", "application/json")
        .body(if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        })
        .unwrap();
    let result = app.clone().oneshot(req).await.unwrap();
    let status = result.status();
    let bytes = to_bytes(result.into_body(), 65536).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn login(app: &Router, db: &PgPool) -> (String, String) {
    let email = format!("{}@example.test", Uuid::new_v4());
    let credentials = json!({"email":email,"password":"Fixture-Correct-42!Pass"});
    assert!(
        call(app, "/auth/register", "", credentials.clone())
            .await
            .0
            .is_success()
    );
    let code: String =
        sqlx::query_scalar("SELECT code FROM local_mail WHERE email=$1 AND purpose='verify'")
            .bind(&email)
            .fetch_one(db)
            .await
            .unwrap();
    assert!(
        call(app, "/auth/verify", "", json!({"email":email,"code":code}))
            .await
            .0
            .is_success()
    );
    let (status, response) = call(app, "/auth/login", "", credentials).await;
    assert!(status.is_success());
    (email, response["access_token"].as_str().unwrap().to_owned())
}

fn address(key: &SigningKey) -> String {
    let public = key.verifying_key().to_encoded_point(false);
    let hash = Keccak256::digest(&public.as_bytes()[1..]);
    format!("0x{}", hex::encode(&hash[12..]))
}

fn signature(key: &SigningKey, message: &str) -> String {
    let digest = Keccak256::new_with_prefix(format!(
        "\x19Ethereum Signed Message:\n{}{message}",
        message.len()
    ));
    let (sig, v) = key.sign_digest_recoverable(digest).unwrap();
    format!("0x{}{:02x}", hex::encode(sig.to_bytes()), 27 + v.to_byte())
}

async fn challenge(app: &Router, token: &str, key: &SigningKey) -> Value {
    let (status, response) = call(
        app,
        "/me/wallet/challenge",
        token,
        json!({"address":address(key)}),
    )
    .await;
    assert!(status.is_success());
    let message = response["message"].as_str().unwrap();
    assert!(message.starts_with("localhost wants you to sign in with your Ethereum account:\n"));
    assert!(message.contains("\nVersion: 1\nChain ID: 31337\nNonce: "));
    assert!(message.contains("\nExpiration Time: "));
    response
}

async fn confirm(app: &Router, token: &str, challenge: &Value, sig: &str) -> (StatusCode, Value) {
    call(
        app,
        "/me/wallet/confirm",
        token,
        json!({"challenge_id":challenge["challenge_id"],"signature":sig}),
    )
    .await
}

#[tokio::test]
async fn signatures_are_bound_to_session_action_domain_chain_and_address() {
    let db = support::database().await;
    let app = sagapps::application(db.clone());
    let (email, token) = login(&app, &db).await;
    let (_, other) = login(&app, &db).await;
    let key = SigningKey::random(&mut rand::rngs::OsRng);
    let proof = challenge(&app, &token, &key).await;
    let message = proof["message"].as_str().unwrap();
    let sig = signature(&key, message);
    let (_, second) = call(
        &app,
        "/auth/login",
        "",
        json!({"email":email,"password":"Fixture-Correct-42!Pass"}),
    )
    .await;
    for unauthorized in [&other, second["access_token"].as_str().unwrap()] {
        assert!(
            confirm(&app, unauthorized, &proof, &sig)
                .await
                .0
                .is_client_error()
        );
    }
    for invalid in [
        signature(&key, &message.replace("localhost", "other.example")),
        signature(&key, &message.replace("31337", "1")),
        signature(&key, &message.replace("Link", "Unlink")),
        signature(&SigningKey::random(&mut rand::rngs::OsRng), message),
        format!("{}ff", &sig[..130]),
        "0x00".to_owned(),
    ] {
        assert!(
            confirm(&app, &token, &proof, &invalid)
                .await
                .0
                .is_client_error()
        );
    }
    let (status, link) = confirm(&app, &token, &proof, &sig).await;
    assert!(status.is_success());
    assert_eq!(link["version"], 1);
    let notice: String =
        sqlx::query_scalar("SELECT code FROM local_mail WHERE email=$1 AND purpose='wallet'")
            .bind(&email)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(notice, "linked");
    assert!(
        confirm(&app, &token, &proof, &sig)
            .await
            .0
            .is_client_error()
    );
    let duplicate = challenge(&app, &other, &key).await;
    let duplicate_sig = signature(&key, duplicate["message"].as_str().unwrap());
    assert_eq!(
        confirm(&app, &other, &duplicate, &duplicate_sig).await.0,
        StatusCode::CONFLICT
    );
    let (status, unlink) = call(&app, "/me/wallet", &token, Value::Null).await;
    assert!(status.is_success());
    assert_eq!(unlink["version"], 2);
    let notices: Vec<String> = sqlx::query_scalar(
        "SELECT code FROM local_mail WHERE email=$1 AND purpose='wallet' ORDER BY code",
    )
    .bind(&email)
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(notices, ["unlinked"]);
    let events:i64=sqlx::query_scalar("SELECT count(*) FROM outbox_events e JOIN accounts a ON e.payload->>'account_id'=a.id::text WHERE topic='WalletChanged' AND a.email=$1 AND e.payload->>'policy_version'='pilot-v1'")
        .bind(&email).fetch_one(&db).await.unwrap();
    assert_eq!(events, 2);
}

#[tokio::test]
async fn new_challenge_replaces_the_previous_one() {
    let db = support::database().await;
    let app = sagapps::application(db.clone());
    let (_, token) = login(&app, &db).await;
    let key = SigningKey::random(&mut rand::rngs::OsRng);
    let previous = challenge(&app, &token, &key).await;
    let current = challenge(&app, &token, &key).await;
    let stale_signature = signature(&key, previous["message"].as_str().unwrap());
    let current_signature = signature(&key, current["message"].as_str().unwrap());
    assert_eq!(
        confirm(&app, &token, &previous, &stale_signature).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        confirm(&app, &token, &current, &current_signature).await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn challenge_and_reauthentication_expire() {
    let db = support::database().await;
    let app = sagapps::application(db.clone());
    let (email, token) = login(&app, &db).await;
    let key = SigningKey::random(&mut rand::rngs::OsRng);
    let proof = challenge(&app, &token, &key).await;
    let expired = proof["message"]
        .as_str()
        .unwrap()
        .split("Issued At: ")
        .next()
        .unwrap()
        .to_owned()
        + "Issued At: 2020-01-01T00:00:00.000000Z\nExpiration Time: 2020-01-01T00:05:00.000000Z";
    let sig = signature(&key, &expired);
    sqlx::query("UPDATE wallet_challenges SET issued_at='2020-01-01T00:00:00Z' WHERE id=$1")
        .bind(
            proof["challenge_id"]
                .as_str()
                .unwrap()
                .parse::<Uuid>()
                .unwrap(),
        )
        .execute(&db)
        .await
        .unwrap();
    assert!(
        confirm(&app, &token, &proof, &sig)
            .await
            .0
            .is_client_error()
    );
    let fresh = challenge(&app, &token, &key).await;
    sqlx::query("UPDATE sessions SET authenticated_at=now()-interval '6 minutes' WHERE account_id=(SELECT id FROM accounts WHERE email=$1)")
        .bind(email).execute(&db).await.unwrap();
    let sig = signature(&key, fresh["message"].as_str().unwrap());
    assert_eq!(
        confirm(&app, &token, &fresh, &sig).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            "/me/wallet/challenge",
            &token,
            json!({"address":address(&key)})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, "/me/wallet", &token, Value::Null).await.0,
        StatusCode::FORBIDDEN
    );
}
