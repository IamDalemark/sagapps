use super::{
    internal,
    registration::{self, Credentials, limit, normalize},
};
use crate::platform::http::Input;
use argon2::{Argon2, PasswordHash, PasswordVerifier};
use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use rand::{RngCore, rngs::OsRng};
use serde::Deserialize;
use serde_json::{Value, json};
use sha3::{Digest, Sha3_256};
use sqlx::{PgPool, Postgres, Transaction};
use std::net::SocketAddr;
use uuid::Uuid;

type Reply = Result<Json<Value>, StatusCode>;
type Tx = Transaction<'static, Postgres>;

pub(super) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/auth/refresh", post(refresh))
        .route("/auth/reset", post(reset))
        .route("/me", get(me))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Token {
    refresh_token: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reset {
    email: String,
    code: String,
    password: String,
}

#[derive(sqlx::FromRow)]
pub struct Principal {
    pub account_id: Uuid,
    pub session_id: Uuid,
    pub authenticated_at: DateTime<Utc>,
}

fn token() -> String {
    let mut secret = [0u8; 32];
    OsRng.fill_bytes(&mut secret);
    hex::encode(secret)
}
fn digest(raw: &str) -> Vec<u8> {
    Sha3_256::digest(raw.as_bytes()).to_vec()
}

pub async fn principal(db: &PgPool, headers: &HeaderMap) -> Result<Principal, StatusCode> {
    let raw = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    sqlx::query_as("SELECT id AS session_id, account_id, authenticated_at FROM sessions WHERE access_hash=$1 AND used_at IS NULL AND revoked_at IS NULL AND access_expires_at>now()")
        .bind(digest(raw)).fetch_optional(db).await.map_err(internal)?.ok_or(StatusCode::UNAUTHORIZED)
}

async fn issue(tx: &mut Tx, account: Uuid, family: Uuid, auth_time: DateTime<Utc>) -> Reply {
    let access = token();
    let refresh = token();
    sqlx::query("INSERT INTO sessions(id,account_id,family_id,authenticated_at,access_hash,refresh_hash) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(Uuid::new_v4()).bind(account).bind(family).bind(auth_time).bind(digest(&access)).bind(digest(&refresh))
        .execute(&mut **tx).await.map_err(internal)?;
    Ok(Json(json!({"access_token":access,"refresh_token":refresh})))
}

async fn login(
    State(db): State<PgPool>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    Input(input): Input<Credentials>,
) -> Reply {
    let email = normalize(&input.email)?;
    if let Some(Extension(ConnectInfo(addr))) = peer {
        limit(&db, "origin", &addr.ip().to_string(), 60).await?;
    }
    limit(&db, "login", &email, 10).await?;
    if input.password.len() > 128 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let Some((account, hash)) = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id,password_hash FROM accounts WHERE email=$1 AND verified_at IS NOT NULL",
    )
    .bind(email)
    .fetch_optional(&db)
    .await
    .map_err(internal)?
    else {
        // Match the work for an unknown account to the existing-account path.
        registration::hash_password("dummy login credential".into()).await?;
        return Err(StatusCode::UNAUTHORIZED);
    };
    let stored = hash.clone();
    let ok = tokio::task::spawn_blocking(move || {
        PasswordHash::new(&stored).is_ok_and(|ph| {
            Argon2::default()
                .verify_password(input.password.as_bytes(), &ph)
                .is_ok()
        })
    })
    .await
    .map_err(internal)?;
    if !ok {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let mut tx = db.begin().await.map_err(internal)?;
    let now: DateTime<Utc> = sqlx::query_scalar(
        "SELECT now() FROM accounts WHERE id=$1 AND password_hash=$2 FOR UPDATE",
    )
    .bind(account)
    .bind(hash)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal)?
    .ok_or(StatusCode::UNAUTHORIZED)?;
    let pair = issue(&mut tx, account, Uuid::new_v4(), now).await?;
    tx.commit().await.map_err(internal)?;
    Ok(pair)
}

#[derive(sqlx::FromRow)]
struct Session {
    id: Uuid,
    account_id: Uuid,
    family_id: Uuid,
    authenticated_at: DateTime<Utc>,
    active: bool,
}

// Serialize all rotations in one family through its account, including logout
// and reset, so a parallel refresh cannot escape family revocation.
async fn lock_session(tx: &mut Tx, token: &Token) -> Result<Option<Session>, StatusCode> {
    let hash = digest(&token.refresh_token);
    sqlx::query("SELECT id FROM accounts WHERE id=(SELECT account_id FROM sessions WHERE refresh_hash=$1) FOR UPDATE")
        .bind(&hash).execute(&mut **tx).await.map_err(internal)?;
    sqlx::query_as("SELECT id,account_id,family_id,authenticated_at,
        (revoked_at IS NULL AND used_at IS NULL AND refresh_expires_at>clock_timestamp()) AS active FROM sessions WHERE refresh_hash=$1")
        .bind(hash).fetch_optional(&mut **tx).await.map_err(internal)
}

async fn revoke(tx: &mut Tx, family: Uuid) -> Result<(), StatusCode> {
    sqlx::query("UPDATE sessions SET revoked_at=now() WHERE family_id=$1 AND revoked_at IS NULL")
        .bind(family)
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
    Ok(())
}

async fn refresh(State(db): State<PgPool>, Input(token): Input<Token>) -> Reply {
    let mut tx = db.begin().await.map_err(internal)?;
    let old = lock_session(&mut tx, &token)
        .await?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    if !old.active {
        revoke(&mut tx, old.family_id).await?;
        tx.commit().await.map_err(internal)?;
        return Err(StatusCode::UNAUTHORIZED);
    }
    sqlx::query("UPDATE sessions SET used_at=now() WHERE id=$1")
        .bind(old.id)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
    let pair = issue(&mut tx, old.account_id, old.family_id, old.authenticated_at).await?;
    tx.commit().await.map_err(internal)?;
    Ok(pair)
}

async fn logout(
    State(db): State<PgPool>,
    Input(token): Input<Token>,
) -> Result<StatusCode, StatusCode> {
    let mut tx = db.begin().await.map_err(internal)?;
    if let Some(old) = lock_session(&mut tx, &token).await? {
        revoke(&mut tx, old.family_id).await?;
    }
    tx.commit().await.map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn reset(
    State(db): State<PgPool>,
    Input(input): Input<Reset>,
) -> Result<StatusCode, StatusCode> {
    let email = normalize(&input.email)?;
    limit(&db, "reset", &email, 5).await?;
    let hash = registration::hash_password(input.password).await?;
    let mut tx = db.begin().await.map_err(internal)?;
    let Some(id) = registration::consume(&mut tx, &email, "reset", &input.code).await? else {
        tx.commit().await.map_err(internal)?;
        return Err(StatusCode::BAD_REQUEST);
    };
    sqlx::query("UPDATE accounts SET password_hash=$2 WHERE id=$1")
        .bind(id)
        .bind(hash)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
    sqlx::query("UPDATE sessions SET revoked_at=now() WHERE account_id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
    tx.commit().await.map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn me(State(db): State<PgPool>, headers: HeaderMap) -> Reply {
    let owner = principal(&db, &headers).await?;
    let email: String = sqlx::query_scalar("SELECT email FROM accounts WHERE id=$1")
        .bind(owner.account_id)
        .fetch_one(&db)
        .await
        .map_err(internal)?;
    let mut roles: Vec<String> =
        sqlx::query_scalar("SELECT role FROM role_grants WHERE account_id=$1 ORDER BY role")
            .bind(owner.account_id)
            .fetch_all(&db)
            .await
            .map_err(internal)?;
    roles.push("contributor".into());
    let wallet = super::wallet::wallet_snapshot(&db, owner.account_id)
        .await
        .map_err(internal)?
        .map(|(address, _)| format!("{}…{}", &address[..6], &address[38..]));
    let enrolled: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT FROM pilot_enrollments WHERE account_id=$1)")
            .bind(owner.account_id)
            .fetch_one(&db)
            .await
            .map_err(internal)?;
    Ok(Json(
        json!({"id":owner.account_id,"email":email,"roles":roles,"enrolled":enrolled,"wallet":wallet,"consent":super::consent::current(&db,owner.account_id).await?}),
    ))
}
