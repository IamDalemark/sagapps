use crate::platform::{
    chain::{Error, LocalChain, Observation, Status},
    outbox,
};
use alloy::{
    primitives::{B256, keccak256},
    sol,
    sol_types::SolCall,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

sol! {
 function rootOf(bytes32 id) external view returns(bytes32);
 function anchorBatch(bytes32 id,bytes32 root) external;
}

#[derive(sqlx::FromRow)]
struct Job {
    batch_id: Vec<u8>,
    root: Vec<u8>,
    state: String,
    transaction_hash: Option<Vec<u8>>,
    block_hash: Option<Vec<u8>>,
    failures: i32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    transaction_hash: B256,
}

enum Progress {
    Submitted(B256),
    Mined(B256, Observation),
}

async fn reconcile(chain: &LocalChain, job: &Job) -> Result<Progress, Error> {
    chain.validate().await?;
    let id = B256::from_slice(&job.batch_id);
    let root = B256::from_slice(&job.root);
    let d = chain.deployment;
    let query = format!("0x{}", hex::encode(rootOfCall { id }.abi_encode()));
    let actual: B256 = chain
        .request("eth_call", json!([{"to":d.registry,"data":query},"latest"]))
        .await?;
    if actual.is_zero() {
        if job.state == "confirmed" {
            return Err(Error::Conflict);
        }
        if let Some(hash) = job.transaction_hash.as_deref() {
            let tx = B256::from_slice(hash);
            let known: Option<Value> = chain
                .request("eth_getTransactionByHash", json!([tx]))
                .await?;
            if let Some(info) = known {
                if info["blockHash"].is_null() {
                    return Ok(Progress::Submitted(tx));
                }
                // A mined transaction without a matching write needs operator review.
                let receipt: Option<Value> = chain
                    .request("eth_getTransactionReceipt", json!([tx]))
                    .await?;
                if receipt.is_some_and(|r| r["status"] == "0x0") {
                    return Err(Error::Conflict);
                }
                return Ok(Progress::Submitted(tx));
            }
        }
        let data = format!(
            "0x{}",
            hex::encode(anchorBatchCall { id, root }.abi_encode())
        );
        let tx: B256 = chain
            .request(
                "eth_sendTransaction",
                json!([{"from":d.publisher,"to":d.registry,"data":data,"chainId":"0x7a69"}]),
            )
            .await?;
        return Ok(Progress::Submitted(tx));
    }
    if actual != root {
        return Err(Error::Conflict);
    }
    let topics = [keccak256("BatchAnchored(bytes32,bytes32)"), id];
    let logs: Vec<Event> = chain
        .request(
            "eth_getLogs",
            json!([{"address":d.registry,"topics":topics,"fromBlock":"0x0","toBlock":"latest"}]),
        )
        .await?;
    let [event] = logs.as_slice() else {
        return Err(Error::Rpc);
    };
    let tx = event.transaction_hash;
    let Some(obs) = chain.observe(tx, &topics, root.as_slice(), true).await? else {
        return Ok(Progress::Submitted(tx));
    };
    if obs.status == Status::Conflict
        || (job.state == "confirmed"
            && (job.block_hash.as_deref() != Some(obs.block.as_slice())
                || job.transaction_hash.as_deref() != Some(tx.as_slice())))
    {
        return Err(Error::Conflict);
    }
    Ok(Progress::Mined(tx, obs))
}

/// Claim one due manifest, release PostgreSQL before RPC, then fence stale responses by lease ID.
pub async fn anchor_next(db: &PgPool, chain: &LocalChain) -> Result<bool, sqlx::Error> {
    let lease = Uuid::new_v4();
    let mut tx = db.begin().await?;
    let job:Option<Job>=sqlx::query_as("UPDATE proof_batches SET lease_id=$1,check_after=now()+interval '2 minutes'
 WHERE batch_id=(SELECT batch_id FROM proof_batches WHERE check_after<=now() AND state<>'halted'
 AND chain_id=$2 AND registry=$3 AND (state='confirmed' OR NOT EXISTS(SELECT FROM proof_batches WHERE pause_writes))
 ORDER BY check_after,decision_day LIMIT 1 FOR UPDATE SKIP LOCKED)
 RETURNING batch_id,root,state,transaction_hash,block_hash,failures")
 .bind(lease).bind(chain.deployment.chain_id as i64).bind(chain.deployment.registry.as_slice()).fetch_optional(&mut *tx).await?;
    let Some(job) = job else {
        tx.rollback().await?;
        return Ok(false);
    };
    sqlx::query("INSERT INTO anchor_attempts(id,batch_id) VALUES($1,$2)")
        .bind(lease)
        .bind(&job.batch_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let result = reconcile(chain, &job).await;
    let confirmed = job.state == "confirmed";
    let mut hash = job.transaction_hash;
    let mut block = None;
    let mut method = None;
    let mut number = None;
    let mut failures = 0;
    let state = match result {
        Err(Error::Conflict) => "halted",
        Err(_) => {
            failures = job.failures.saturating_add(1);
            if confirmed { "confirmed" } else { "delayed" }
        }
        Ok(Progress::Submitted(tx)) => {
            hash = Some(tx.to_vec());
            if confirmed { "halted" } else { "submitted" }
        }
        Ok(Progress::Mined(tx, r)) => {
            hash = Some(tx.to_vec());
            block = Some(r.block.to_vec());
            method = Some(r.method);
            number = Some(r.number as i64);
            if r.status == Status::Confirmed {
                "confirmed"
            } else if confirmed {
                "halted"
            } else {
                "submitted"
            }
        }
    };
    let pause = confirmed && state == "halted";
    let delay: i32 = if failures > 0 {
        1 << failures.min(9)
    } else if confirmed || state == "confirmed" {
        3600
    } else {
        10
    };
    let mut tx = db.begin().await?;
    let updated=sqlx::query("UPDATE proof_batches SET state=$2,lease_id=NULL,transaction_hash=$3,
 block_hash=coalesce($4,block_hash),block_number=coalesce($5,block_number),finality_method=coalesce($6,finality_method),
 check_after=now()+$7*interval '1 second',failures=$8,pause_writes=$9 WHERE lease_id=$1 AND batch_id=$10")
 .bind(lease).bind(state).bind(&hash).bind(&block).bind(number).bind(method).bind(delay).bind(failures).bind(pause).bind(&job.batch_id).execute(&mut *tx).await?;
    if updated.rows_affected() == 0 {
        tx.rollback().await?;
        return Ok(false);
    }
    sqlx::query("UPDATE anchor_attempts SET finished_at=now(),outcome=$2,transaction_hash=$3,block_hash=$4,finality_method=$5 WHERE id=$1")
 .bind(lease).bind(if failures>0{"delayed"}else{state}).bind(hash).bind(block).bind(method).execute(&mut *tx).await?;
    let id = format!("0x{}", hex::encode(job.batch_id));
    let payload = json!({"version":1,"batch_id":id});
    if state == "confirmed" && !confirmed {
        outbox::publish(&mut tx, "BatchConfirmed", &id, &payload).await?;
    }
    if state == "halted" || failures == 5 {
        eprintln!("proof anchor requires operator review");
        outbox::publish(&mut tx, "BatchAlert", &id, &payload).await?;
    }
    tx.commit().await?;
    Ok(true)
}
