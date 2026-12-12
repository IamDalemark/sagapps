use super::internal;
use crate::platform::http::Input;
use argon2::{Argon2, PasswordHasher, password_hash::SaltString};
use axum::{extract::State, http::StatusCode};
use rand::{Rng, rngs::OsRng};
use serde::Deserialize;
use sha3::{Digest, Sha3_256};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

type Tx = Transaction<'static, Postgres>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Credentials {
    pub email: String,
    pub password: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Verification {
    email: String,
    code: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Recovery {
    email: String,
}

pub(super) fn normalize(raw: &str) -> Result<String, StatusCode> {
    let email = raw.trim().to_ascii_lowercase();
    let Some((user, domain)) = email.split_once('@') else {
        return Err(StatusCode::BAD_REQUEST);
    };
    if email.len() > 254
        || user.is_empty()
        || user.len() > 64
        || domain.contains('@')
        || !domain.contains('.')
        || domain.split('.').any(str::is_empty)
        || !email.bytes().all(|c| c.is_ascii_graphic())
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(email)
}

pub(super) async fn hash_password(password: String) -> Result<String, StatusCode> {
    if !(12..=128).contains(&password.len()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(internal)
    })
    .await
    .map_err(internal)?
}

pub(super) async fn limit(
    db: &PgPool,
    scope: &str,
    value: &str,
    max: i32,
) -> Result<(), StatusCode> {
    let key = Sha3_256::digest(format!("{scope}:{value}"));
    let attempts:i32=sqlx::query_scalar("INSERT INTO auth_limits(bucket,attempts,expires_at) VALUES ($1,1,now()+interval '10 minutes')
    ON CONFLICT(bucket) DO UPDATE SET
        attempts=CASE WHEN auth_limits.expires_at<=now() THEN 1 ELSE auth_limits.attempts+1 END,
        expires_at=CASE WHEN auth_limits.expires_at<=now() THEN EXCLUDED.expires_at ELSE auth_limits.expires_at END RETURNING attempts")
        .bind(key.as_slice()).fetch_one(db).await.map_err(internal)?;
    if attempts > max {
        Err(StatusCode::TOO_MANY_REQUESTS)
    } else {
        Ok(())
    }
}

async fn issue(tx: &mut Tx, id: Uuid, email: &str, purpose: &str) -> Result<(), StatusCode> {
    let code = format!("{:06}", OsRng.gen_range(0..1_000_000));
    let digest = Sha3_256::digest(format!("{id}:{purpose}:{code}"));
    sqlx::query("INSERT INTO auth_codes(account_id,purpose,digest,expires_at) VALUES ($1,$2,$3,now()+interval '10 minutes')
        ON CONFLICT(account_id,purpose) DO UPDATE SET digest=EXCLUDED.digest, attempts=0, expires_at=EXCLUDED.expires_at")
        .bind(id).bind(purpose).bind(digest.as_slice()).execute(&mut **tx).await.map_err(internal)?;
    sqlx::query(
        "INSERT INTO local_mail(email,purpose,code) VALUES ($1,$2,$3)
        ON CONFLICT(email,purpose) DO UPDATE SET code=EXCLUDED.code,created_at=now()",
    )
    .bind(email)
    .bind(purpose)
    .bind(code)
    .execute(&mut **tx)
    .await
    .map_err(internal)?;
    Ok(())
}

pub(super) async fn register(
    State(db): State<PgPool>,
    Input(input): Input<Credentials>,
) -> Result<StatusCode, StatusCode> {
    let email = normalize(&input.email)?;
    limit(&db, "register", &email, 5).await?;
    let password = hash_password(input.password).await?;
    let mut tx = db.begin().await.map_err(internal)?;
    let id:Option<Uuid>=sqlx::query_scalar("INSERT INTO accounts(id,email,password_hash) VALUES ($1,$2,$3)
        ON CONFLICT(email) DO UPDATE SET password_hash=EXCLUDED.password_hash WHERE accounts.verified_at IS NULL RETURNING id")
        .bind(Uuid::new_v4()).bind(&email).bind(password).fetch_optional(&mut *tx).await.map_err(internal)?;
    if let Some(id) = id {
        issue(&mut tx, id, &email, "verify").await?;
    }
    tx.commit().await.map_err(internal)?;
    Ok(StatusCode::ACCEPTED)
}

pub(super) async fn recover(
    State(db): State<PgPool>,
    Input(input): Input<Recovery>,
) -> Result<StatusCode, StatusCode> {
    let email = normalize(&input.email)?;
    limit(&db, "recover", &email, 5).await?;
    let mut tx = db.begin().await.map_err(internal)?;
    let id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM accounts WHERE email=$1 AND verified_at IS NOT NULL FOR UPDATE",
    )
    .bind(&email)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal)?;
    if let Some(id) = id {
        issue(&mut tx, id, &email, "reset").await?;
    }
    tx.commit().await.map_err(internal)?;
    Ok(StatusCode::ACCEPTED)
}

// Lock the account before the challenge to match issuance order. Commit even
// unsuccessful guesses, so a rollback cannot restore an attempt.
pub(super) async fn consume(
    tx: &mut Tx,
    email: &str,
    purpose: &str,
    code: &str,
) -> Result<Option<Uuid>, StatusCode> {
    let id: Option<Uuid> = sqlx::query_scalar("SELECT id FROM accounts WHERE email=$1 FOR UPDATE")
        .bind(email)
        .fetch_optional(&mut **tx)
        .await
        .map_err(internal)?;
    let Some(id) = id else { return Ok(None) };
    let digest = Sha3_256::digest(format!("{id}:{purpose}:{code}"));
    let matched:Option<bool>=sqlx::query_scalar("UPDATE auth_codes SET attempts=attempts+1
        WHERE account_id=$1 AND purpose=$2 AND attempts<5 AND expires_at>clock_timestamp() RETURNING digest=$3")
        .bind(id).bind(purpose).bind(digest.as_slice()).fetch_optional(&mut **tx).await.map_err(internal)?;
    if matched != Some(true) {
        return Ok(None);
    }
    sqlx::query("DELETE FROM auth_codes WHERE account_id=$1 AND purpose=$2")
        .bind(id)
        .bind(purpose)
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
    sqlx::query("DELETE FROM local_mail WHERE email=$1 AND purpose=$2")
        .bind(email)
        .bind(purpose)
        .execute(&mut **tx)
        .await
        .map_err(internal)?;
    Ok(Some(id))
}

pub(super) async fn verify(
    State(db): State<PgPool>,
    Input(input): Input<Verification>,
) -> Result<StatusCode, StatusCode> {
    let email = normalize(&input.email)?;
    let mut tx = db.begin().await.map_err(internal)?;
    let account = consume(&mut tx, &email, "verify", &input.code).await?;
    if let Some(id) = account {
        sqlx::query("UPDATE accounts SET verified_at=now() WHERE id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(internal)?;
    }
    tx.commit().await.map_err(internal)?;
    account
        .map(|_| StatusCode::NO_CONTENT)
        .ok_or(StatusCode::BAD_REQUEST)
}
