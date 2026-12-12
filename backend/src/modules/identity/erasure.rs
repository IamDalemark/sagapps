use super::{internal, sessions::principal};
use crate::platform::{http::Input, outbox};
use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::delete,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha3::{Digest, Sha3_256};
use sqlx::{PgPool, Postgres, Transaction};
use std::collections::HashSet;
use uuid::Uuid;

pub(super) fn routes() -> Router<PgPool> {
    Router::new().route("/me", delete(erase))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirmation {
    confirm: bool,
}

#[derive(Serialize, Deserialize, sqlx::FromRow)]
pub struct Tombstone {
    pub account_digest: String,
    pub erased_at: DateTime<Utc>,
}

/// Only hash the random account ID, never a guessable email, wallet or device identifier.
pub fn account_digest(account: Uuid) -> String {
    hex::encode(
        Sha3_256::new()
            .chain_update(b"sagapps/erasure/v1\0")
            .chain_update(account.as_bytes())
            .finalize(),
    )
}

async fn erase(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Input(input): Input<Confirmation>,
) -> Result<StatusCode, StatusCode> {
    let caller = principal(&db, &headers).await?;
    let key = headers
        .get("idempotency-key")
        .and_then(|h| h.to_str().ok())
        .filter(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_graphic()))
        .ok_or(StatusCode::BAD_REQUEST)?;
    if !input.confirm {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut tx = db.begin().await.map_err(internal)?;
    let account = caller.account_id;
    let key_hash = Sha3_256::digest(key.as_bytes());
    // Match the shared retry lock, but never re-insert a cache row for a deleted
    // caller. Retries after commit fail authentication. Delivery retries use the outbox.
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || encode($2, 'hex'), 0))",
    )
    .bind(account)
    .bind(key_hash.as_slice())
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    let email: String = sqlx::query_scalar("SELECT email FROM accounts WHERE id=$1 FOR UPDATE")
        .bind(account)
        .fetch_optional(&mut *tx)
        .await
        .map_err(internal)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let fresh: bool = sqlx::query_scalar(
        "SELECT authenticated_at > clock_timestamp()-interval '5 minutes'
        FROM sessions WHERE id=$1 AND account_id=$2 AND used_at IS NULL AND revoked_at IS NULL
        AND access_expires_at>clock_timestamp() FOR UPDATE",
    )
    .bind(caller.session_id)
    .bind(account)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal)?
    .ok_or(StatusCode::UNAUTHORIZED)?;
    if !fresh {
        return Err(StatusCode::FORBIDDEN);
    }
    if sqlx::query("SELECT 1 FROM mutation_requests WHERE caller_id=$1 AND key_hash=$2")
        .bind(account)
        .bind(key_hash.as_slice())
        .fetch_optional(&mut *tx)
        .await
        .map_err(internal)?
        .is_some()
    {
        return Err(StatusCode::CONFLICT);
    }
    let marker = Tombstone {
        account_digest: account_digest(account),
        erased_at: Utc::now(),
    };
    purge(&mut tx, account, &email).await.map_err(internal)?;
    record(&mut tx, &marker).await.map_err(internal)?;
    tx.commit().await.map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn purge(
    tx: &mut Transaction<'_, Postgres>,
    account: Uuid,
    email: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM local_mail WHERE email=$1")
        .bind(email)
        .execute(&mut **tx)
        .await?;
    for scope in ["register", "login", "recover", "reset"] {
        let bucket = Sha3_256::digest(format!("{scope}:{email}"));
        sqlx::query("DELETE FROM auth_limits WHERE bucket=$1")
            .bind(bucket.as_slice())
            .execute(&mut **tx)
            .await?;
    }
    sqlx::query("UPDATE operator_audit SET actor_id=NULL WHERE actor_id=$1")
        .bind(account)
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM mutation_requests WHERE caller_id=$1")
        .bind(account)
        .execute(&mut **tx)
        .await?;

    // Lock the event first, preventing a concurrent lease from adding a new checkpoint.
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM outbox_events
        WHERE topic IN ('WalletChanged','ConsentChanged') AND payload->>'account_id'=$1 FOR UPDATE",
    )
    .bind(account.to_string())
    .fetch_all(&mut **tx)
    .await?;
    sqlx::query("DELETE FROM outbox_deliveries WHERE event_id=ANY($1)")
        .bind(&ids)
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM outbox_events WHERE id=ANY($1)")
        .bind(&ids)
        .execute(&mut **tx)
        .await?;
    // Credentials, installations, consent, grants and wallet mappings cascade.
    sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(account)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn record(tx: &mut Transaction<'_, Postgres>, marker: &Tombstone) -> Result<(), sqlx::Error> {
    let inserted = sqlx::query(
        "INSERT INTO erasure_tombstones(account_digest,erased_at) VALUES ($1,$2)
        ON CONFLICT DO NOTHING",
    )
    .bind(&marker.account_digest)
    .bind(marker.erased_at)
    .execute(&mut **tx)
    .await?;
    if inserted.rows_affected() > 0 {
        sqlx::query("INSERT INTO operator_audit(id,action,reason) VALUES ($1,'account.erased','confirmed by owner')")
            .bind(Uuid::new_v4()).execute(&mut **tx).await?;
    }
    outbox::publish(
        tx,
        "AccountErasureRequested",
        &marker.account_digest,
        &json!({"version":1,"account_digest":marker.account_digest}),
    )
    .await?;
    Ok(())
}

pub async fn export_tombstones(db: &PgPool) -> Result<Vec<Tombstone>, sqlx::Error> {
    sqlx::query_as(
        "SELECT account_digest, erased_at FROM erasure_tombstones ORDER BY account_digest",
    )
    .fetch_all(db)
    .await
}

/// Import the separately retained deletion set before allowing reads from an
/// isolated restore. Dispatch even if this backup lacks the account itself.
pub async fn apply_tombstones(db: &PgPool, markers: &[Tombstone]) -> Result<usize, sqlx::Error> {
    let mut tx = db.begin().await?;
    let digests: HashSet<_> = markers.iter().map(|m| m.account_digest.as_str()).collect();
    let mut removed = 0;
    for (account, email) in
        sqlx::query_as::<_, (Uuid, String)>("SELECT id,email FROM accounts ORDER BY id FOR UPDATE")
            .fetch_all(&mut *tx)
            .await?
    {
        if digests.contains(account_digest(account).as_str()) {
            purge(&mut tx, account, &email).await?;
            removed += 1;
        }
    }
    for marker in markers {
        record(&mut tx, marker).await?;
    }
    tx.commit().await?;
    Ok(removed)
}
