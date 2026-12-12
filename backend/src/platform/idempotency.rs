use serde_json::Value;
use sha3::{Digest, Sha3_256};
use sqlx::{PgPool, Postgres, Transaction};
use std::pin::Pin;
use uuid::Uuid;

#[derive(Clone, Copy)]
pub enum Kind {
    Json,
    Credentials,
    Export,
}

#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub caller: Uuid,
    pub key: &'a str,
    /// Include the method, path with object IDs and any relevant query parameters.
    pub operation: &'a str,
    pub body: &'a [u8],
    pub kind: Kind,
}

#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub resource_id: Uuid,
    /// Absent on sensitive or expired retries. Resolve the ID under current access rules.
    pub response: Option<Value>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid idempotency key")]
    InvalidKey,
    #[error("forbidden")]
    Forbidden,
    #[error("idempotency conflict")]
    Conflict,
    #[error("request storage failed")]
    Database(#[from] sqlx::Error),
}

type Tx = Transaction<'static, Postgres>;
type Action<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

/// Authorize every attempt under the same lock as the mutation. Both callbacks
/// run in the request transaction and must only perform local database work.
pub async fn execute(
    pool: &PgPool,
    request: Request<'_>,
    authorize: impl for<'a> FnOnce(&'a mut Tx) -> Action<'a, bool>,
    mutate: impl for<'a> FnOnce(&'a mut Tx) -> Action<'a, Outcome>,
) -> Result<Outcome, Error> {
    if request.key.is_empty() || !request.key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Error::InvalidKey);
    }

    let key = Sha3_256::digest(request.key.as_bytes());
    let digest = Sha3_256::new()
        .chain_update((request.operation.len() as u64).to_be_bytes())
        .chain_update(request.operation.as_bytes())
        .chain_update(request.body)
        .finalize();
    let mut tx = pool.begin().await?;
    // A collision only serializes unrelated transactions. The full key still
    // determines uniqueness. Lock before the first read, including for new keys.
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || encode($2, 'hex'), 0))",
    )
    .bind(request.caller)
    .bind(key.as_slice())
    .execute(&mut *tx)
    .await?;
    if !authorize(&mut tx).await? {
        return Err(Error::Forbidden);
    }
    let cacheable = matches!(request.kind, Kind::Json);
    let previous = sqlx::query_as::<_, (Vec<u8>, Uuid, Option<Value>)>(
        "SELECT request_digest, resource_id,
                CASE WHEN $3 AND created_at > clock_timestamp() - interval '168 hours' THEN response END
         FROM mutation_requests WHERE caller_id=$1 AND key_hash=$2",
    )
    .bind(request.caller).bind(key.as_slice()).bind(cacheable).fetch_optional(&mut *tx).await?;
    if let Some((stored, resource_id, response)) = previous {
        if stored != digest.as_slice() {
            return Err(Error::Conflict);
        }
        tx.commit().await?;
        return Ok(Outcome {
            resource_id,
            response,
        });
    }

    let outcome = mutate(&mut tx).await?;
    sqlx::query(
        "INSERT INTO mutation_requests (caller_id,key_hash,request_digest,resource_id,response)
         VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(request.caller)
    .bind(key.as_slice())
    .bind(digest.as_slice())
    .bind(outcome.resource_id)
    .bind(outcome.response.as_ref().filter(|_| cacheable))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(outcome)
}

pub async fn purge_expired(pool: &PgPool) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query(
        "UPDATE mutation_requests SET response=NULL
         WHERE response IS NOT NULL AND created_at <= now() - interval '168 hours'",
    )
    .execute(pool)
    .await?
    .rows_affected())
}
