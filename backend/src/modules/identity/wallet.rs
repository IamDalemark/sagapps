use super::sessions::principal;
use crate::platform::{
    http::Input,
    idempotency::{self, Error, Kind, Outcome, Request},
    outbox,
};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, post},
};
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use k256::ecdsa::{RecoveryId, Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha3::{Digest, Keccak256};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

pub fn routes() -> Router<PgPool> {
    Router::new()
        .route("/me/wallet/challenge", post(challenge))
        .route("/me/wallet/confirm", post(confirm))
        .route("/me/wallet", delete(unlink))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Challenge {
    address: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Confirm {
    challenge_id: Uuid,
    signature: String,
}

#[derive(Serialize)]
enum Action {
    Challenge(Challenge),
    Confirm(Confirm),
    Unlink,
}

async fn challenge(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Input(input): Input<Challenge>,
) -> Response {
    if checksum(&input.address).is_none() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    handle(db, headers, Action::Challenge(input)).await
}

async fn confirm(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Input(input): Input<Confirm>,
) -> Response {
    handle(db, headers, Action::Confirm(input)).await
}

async fn unlink(State(db): State<PgPool>, headers: HeaderMap) -> Response {
    handle(db, headers, Action::Unlink).await
}

// ERC-55 canonicalization. Do not silently correct a mistyped mixed-case address.
fn checksum(address: &str) -> Option<String> {
    let raw = address.strip_prefix("0x")?;
    if raw.len() != 40
        || !raw.bytes().all(|b| b.is_ascii_hexdigit())
        || raw.bytes().all(|b| b == b'0')
    {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    let hash = Keccak256::digest(lower.as_bytes());
    let mut result = String::from("0x");
    for (i, c) in lower.bytes().enumerate() {
        let mask = if i % 2 == 0 { 0x80 } else { 0x08 };
        result.push(if hash[i / 2] & mask != 0 {
            c.to_ascii_uppercase()
        } else {
            c
        } as char);
    }
    (raw == lower || raw == raw.to_ascii_uppercase() || address == result).then_some(result)
}

// Local test environment only. Neither the Host header nor client JSON chooses the origin.
fn message(id: Uuid, address: &str, issued: DateTime<Utc>) -> String {
    let nonce = id.simple();
    let start = issued.to_rfc3339_opts(SecondsFormat::Micros, true);
    let end = (issued + Duration::minutes(5)).to_rfc3339_opts(SecondsFormat::Micros, true);
    format!(
        "localhost wants you to sign in with your Ethereum account:\n{address}\n\nLink this test wallet to Sagapps for future test payouts.\n\nURI: https://localhost/v1/me/wallet/confirm\nVersion: 1\nChain ID: 31337\nNonce: {nonce}\nIssued At: {start}\nExpiration Time: {end}"
    )
}

fn recover(message: &str, signature: &str) -> Option<String> {
    let mut bytes = [0u8; 65];
    hex::decode_to_slice(signature.strip_prefix("0x")?, &mut bytes).ok()?;
    let v = match bytes[64] {
        0 | 1 => bytes[64],
        27 | 28 => bytes[64] - 27,
        _ => return None,
    };
    let sig = Signature::try_from(&bytes[..64]).ok()?;
    if sig.normalize_s().is_some() {
        return None;
    }
    let digest = Keccak256::new()
        .chain_update(format!("\x19Ethereum Signed Message:\n{}", message.len()))
        .chain_update(message);
    let public = VerifyingKey::recover_from_digest(digest, &sig, RecoveryId::from_byte(v)?).ok()?;
    let hash = Keccak256::digest(&public.to_encoded_point(false).as_bytes()[1..]);
    checksum(&format!("0x{}", hex::encode(&hash[12..])))
}

type Tx = Transaction<'static, Postgres>;

async fn active<'a>(
    db: impl sqlx::PgExecutor<'a>,
    account: Uuid,
    session: Uuid,
    id: Uuid,
) -> Result<(String, String), Error> {
    let (address, issued) = sqlx::query_as::<_, (String, DateTime<Utc>)>(
        "SELECT address,issued_at FROM wallet_challenges
         WHERE id=$1 AND account_id=$2 AND session_id=$3
           AND issued_at > clock_timestamp()-interval '5 minutes'",
    )
    .bind(id)
    .bind(account)
    .bind(session)
    .fetch_optional(db)
    .await?
    .ok_or(Error::Forbidden)?;
    Ok((message(id, &address, issued), address))
}

async fn handle(db: PgPool, headers: HeaderMap, action: Action) -> Response {
    let owner = match principal(&db, &headers).await {
        Ok(owner) => owner,
        Err(status) => return status.into_response(),
    };
    match execute(&db, &headers, action, owner.account_id, owner.session_id).await {
        Ok(value) => Json(value).into_response(),
        Err(error) => error.into_response(),
    }
}

async fn execute(
    db: &PgPool,
    headers: &HeaderMap,
    action: Action,
    account: Uuid,
    session: Uuid,
) -> Result<Value, Error> {
    let key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .ok_or(Error::InvalidKey)?;
    let challenge = matches!(action, Action::Challenge(_));
    // Include the authenticated session in the digest. The caller's signature
    // and challenge message never enter the response cache.
    let body = serde_json::to_vec(&(session, &action)).map_err(|_| Error::Forbidden)?;
    let request = Request {
        caller: account,
        key,
        operation: "wallet",
        body: &body,
        kind: if challenge {
            Kind::Credentials
        } else {
            Kind::Json
        },
    };
    let result = idempotency::execute(
        db,
        request,
        move |tx| {
            Box::pin(async move {
                // Serialize changes per owner, including invalidation of older challenges.
                let valid = sqlx::query_scalar::<_, Uuid>(
                    "SELECT a.id FROM accounts a JOIN sessions s ON s.account_id=a.id
                 WHERE a.id=$1 AND s.id=$2 AND a.verified_at IS NOT NULL
                   AND s.revoked_at IS NULL AND s.used_at IS NULL
                   AND s.access_expires_at>clock_timestamp()
                   AND s.authenticated_at>clock_timestamp()-interval '5 minutes'
                 FOR UPDATE OF a,s",
                )
                .bind(account)
                .bind(session)
                .fetch_optional(&mut **tx)
                .await?;
                Ok(valid.is_some())
            })
        },
        move |tx| {
            Box::pin(async move {
                match action {
                    Action::Challenge(input) => {
                        sqlx::query("DELETE FROM wallet_challenges WHERE account_id=$1 AND issued_at<=clock_timestamp()-interval '5 minutes'")
                            .bind(account)
                            .execute(&mut **tx)
                            .await?;
                        let id = Uuid::new_v4();
                        let address = checksum(&input.address).ok_or(Error::Forbidden)?;
                        sqlx::query(
                            "INSERT INTO wallet_challenges (id,account_id,session_id,address)
                         VALUES ($1,$2,$3,$4)",
                        )
                        .bind(id)
                        .bind(account)
                        .bind(session)
                        .bind(address)
                        .execute(&mut **tx)
                        .await?;
                        Ok(Outcome {
                            resource_id: id,
                            response: None,
                        })
                    }
                    Action::Confirm(input) => {
                        let (text, address) =
                            active(&mut **tx, account, session, input.challenge_id).await?;
                        if recover(&text, &input.signature).as_ref() != Some(&address) {
                            return Err(Error::Forbidden);
                        }
                        change(tx, account, Some(address)).await
                    }
                    Action::Unlink => change(tx, account, None).await,
                }
            })
        },
    )
    .await?;
    if challenge {
        let id = result.resource_id;
        let (text, _) = active(db, account, session, id).await?;
        Ok(json!({"challenge_id":id,"message":text}))
    } else {
        Ok(result
            .response
            .unwrap_or_else(|| json!({"event_id":result.resource_id})))
    }
}

async fn change(tx: &mut Tx, account: Uuid, address: Option<String>) -> Result<Outcome, Error> {
    let linked = address.is_some();
    let version = if let Some(address) = address {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO wallet_links AS w (account_id,address,version) VALUES ($1,$2,1)
             ON CONFLICT (account_id) DO UPDATE SET address=$2, version=w.version+1
             WHERE w.address IS DISTINCT FROM $2 RETURNING version",
        )
        .bind(account)
        .bind(address)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|err| match err {
            sqlx::Error::Database(ref db) if db.is_unique_violation() => Error::Conflict,
            _ => Error::Database(err),
        })?
    } else {
        sqlx::query_scalar(
            "UPDATE wallet_links SET address=NULL, version=version+1
             WHERE account_id=$1 AND address IS NOT NULL RETURNING version",
        )
        .bind(account)
        .fetch_optional(&mut **tx)
        .await?
    }
    .ok_or(Error::Conflict)?;

    sqlx::query("DELETE FROM wallet_challenges WHERE account_id=$1")
        .bind(account)
        .execute(&mut **tx)
        .await?;
    sqlx::query(
        "INSERT INTO local_mail (email,purpose,code)
         SELECT email,'wallet',$2 FROM accounts WHERE id=$1
         ON CONFLICT(email,purpose) DO UPDATE SET code=EXCLUDED.code,created_at=now()",
    )
    .bind(account)
    .bind(if linked { "linked" } else { "unlinked" })
    .execute(&mut **tx)
    .await?;
    let event = outbox::publish(
        tx,
        "WalletChanged",
        &format!("{account}/{version}"),
        &json!({"account_id":account,"version":version,"linked":linked}),
    )
    .await?;
    Ok(Outcome {
        resource_id: event,
        response: Some(json!({"event_id":event,"version":version,"linked":linked})),
    })
}

pub async fn wallet_snapshot(
    db: &PgPool,
    account: Uuid,
) -> Result<Option<(String, i64)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT address,version FROM wallet_links WHERE account_id=$1 AND address IS NOT NULL",
    )
    .bind(account)
    .fetch_optional(db)
    .await
}
