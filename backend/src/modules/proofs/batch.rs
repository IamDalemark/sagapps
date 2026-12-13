use super::{Commitment, Hash, MerkleTree, digest};
use crate::{
    modules::{
        measurements::evidence,
        verification::{ProofCandidate, proof_candidates, proof_policy, verified_fact},
    },
    platform::outbox,
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use rand::{RngCore, rngs::OsRng};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

const RETENTION: Duration = Duration::days(30);
const LOCAL_CHAIN: u64 = 31337;

#[derive(Debug, thiserror::Error)]
pub enum BatchError {
    #[error(transparent)]
    Storage(#[from] sqlx::Error),
    #[error(transparent)]
    Canonical(#[from] serde_json::Error),
    #[error("missing or inconsistent verified evidence")]
    Evidence,
    #[error("invalid registry or mismatched policy")]
    Configuration,
    #[error("randomness unavailable")]
    Entropy,
}

fn random_word() -> Result<Hash, BatchError> {
    let mut bytes = [0; 32];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| BatchError::Entropy)?;
    Ok(bytes)
}

type Tx<'a> = Transaction<'a, Postgres>;

async fn unbatched(
    tx: &mut Tx<'_>,
    now: DateTime<Utc>,
    through: DateTime<Utc>,
    cutoff: DateTime<Utc>,
) -> Result<Vec<ProofCandidate>, sqlx::Error> {
    let mut rows = proof_candidates(tx, now - RETENTION, through, cutoff).await?;
    let handles: Vec<_> = rows.iter().map(|row| row.evidence_handle).collect();
    let assigned: BTreeSet<Uuid> = sqlx::query_scalar(
        "SELECT evidence_handle FROM proof_references WHERE evidence_handle=ANY($1)",
    )
    .bind(handles)
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .collect();
    rows.retain(|row| !assigned.contains(&row.evidence_handle));
    Ok(rows)
}

/// Also run when chain configuration is unavailable. Return a redacted warning count.
pub async fn maintain_receipts(db: &PgPool, now: DateTime<Utc>) -> Result<usize, sqlx::Error> {
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM batch_members WHERE expires_at<=$1")
        .bind(now)
        .execute(&mut *tx)
        .await?;
    let warnings = unbatched(&mut tx, now, now - RETENTION + Duration::days(1), now)
        .await?
        .len();
    tx.commit().await?;
    Ok(warnings)
}

/// Freeze closed UTC days in order, without RPC. Retries never regenerate an existing manifest.
pub async fn freeze_due(
    db: &PgPool,
    now: DateTime<Utc>,
    registry: [u8; 20],
) -> Result<Vec<Hash>, BatchError> {
    if registry == [0; 20] {
        return Err(BatchError::Configuration);
    }
    let mut tx = db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('sagapps/proof-freeze',0))")
        .execute(&mut *tx)
        .await?;
    let today = now.date_naive();
    let cutoff = today.and_time(chrono::NaiveTime::MIN).and_utc();
    let rows = unbatched(&mut tx, now, now, cutoff).await?;
    let frozen: BTreeSet<NaiveDate> =
        sqlx::query_scalar("SELECT decision_day FROM proof_batches WHERE decision_day>=$1")
            .bind((now - RETENTION).date_naive())
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .collect();
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for row in rows {
        let mut day = row.decided_at.date_naive();
        // A decision committed after its day froze joins the next available batch.
        while frozen.contains(&day) {
            day = day.succ_opt().ok_or(BatchError::Evidence)?;
        }
        if day < today {
            groups.entry(day).or_default().push(row);
        }
    }
    let mut ids = vec![];
    for (day, group) in groups {
        ids.push(freeze_day(&mut tx, day, now, registry, group).await?);
    }
    tx.commit().await?;
    Ok(ids)
}

struct Member {
    reading: Uuid,
    handle: Uuid,
    expires: DateTime<Utc>,
    policy: Value,
    payload: Value,
    input: Commitment,
}

async fn freeze_day(
    tx: &mut Tx<'_>,
    day: NaiveDate,
    now: DateTime<Utc>,
    registry: [u8; 20],
    group: Vec<ProofCandidate>,
) -> Result<Hash, BatchError> {
    let batch = random_word()?;
    let mut members = Vec::new();
    let mut leaves = Vec::new();
    for row in group {
        let fact = verified_fact(&mut **tx, row.reading_id)
            .await?
            .ok_or(BatchError::Evidence)?;
        let policy = proof_policy(&fact.policy_version).ok_or(BatchError::Configuration)?;
        let reading = evidence(&mut **tx, row.reading_id)
            .await?
            .ok_or(BatchError::Evidence)?;
        let observation = digest(&reading.payload)?;
        if fact.evidence_handle != row.evidence_handle
            || reading.account_id != fact.account_id
            || reading.digest != fact.digest
            || fact.digest != format!("0x{}", hex::encode(observation))
        {
            return Err(BatchError::Evidence);
        }
        let input = Commitment {
            chain_id: LOCAL_CHAIN,
            registry,
            batch,
            owner: random_word()?,
            observation,
            policy: digest(&policy)?,
            mask: fact.field_mask as u8,
            salt: random_word()?,
        };
        leaves.push(input.leaf().map_err(|_| BatchError::Evidence)?);
        members.push(Member {
            reading: row.reading_id,
            handle: row.evidence_handle,
            expires: fact.captured_at + RETENTION,
            policy,
            payload: reading.payload,
            input,
        });
    }
    let tree = MerkleTree::new(&leaves).ok_or(BatchError::Evidence)?;
    sqlx::query("INSERT INTO proof_batches(batch_id,decision_day,chain_id,registry,root,frozen_at) VALUES($1,$2,$3,$4,$5,$6)")
        .bind(batch.as_slice()).bind(day).bind(LOCAL_CHAIN as i64).bind(registry.as_slice()).bind(tree.root().as_slice()).bind(now).execute(&mut **tx).await?;
    for (index, m) in members.into_iter().enumerate() {
        let siblings: Vec<_> = tree
            .proof(index)
            .ok_or(BatchError::Evidence)?
            .into_iter()
            .map(Vec::from)
            .collect();
        sqlx::query("INSERT INTO proof_references(evidence_handle,batch_id) VALUES($1,$2)")
            .bind(m.handle)
            .bind(batch.as_slice())
            .execute(&mut **tx)
            .await?;
        sqlx::query("INSERT INTO batch_members(reading_id,evidence_handle,batch_id,owner_ref,salt,payload,policy,field_mask,siblings,expires_at)
            VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)")
            .bind(m.reading).bind(m.handle).bind(batch.as_slice()).bind(m.input.owner.as_slice()).bind(m.input.salt.as_slice())
            .bind(m.payload).bind(m.policy).bind(i16::from(m.input.mask)).bind(siblings).bind(m.expires).execute(&mut **tx).await?;
    }
    let id = format!("0x{}", hex::encode(batch));
    outbox::publish(tx, "BatchFrozen", &id, &json!({"version":1,"batch_id":id})).await?;
    Ok(batch)
}
