use super::Hash;
use crate::modules::{identity::sessions::principal, verification::verified_fact};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use chrono::{Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

pub fn routes() -> Router<PgPool> {
    Router::new()
        .route("/batches/{id}", get(public_batch))
        .route("/me/receipts/{reading_id}", get(receipt))
}

pub struct ConfirmedBatch {
    pub batch_id: Hash,
    pub root: Hash,
}

pub async fn confirmed_batch(
    db: &PgPool,
    handle: Uuid,
) -> Result<Option<ConfirmedBatch>, sqlx::Error> {
    let row: Option<(Vec<u8>, Vec<u8>)> = sqlx::query_as(
        "SELECT batch_id,root FROM proof_references JOIN proof_batches USING(batch_id)
 WHERE evidence_handle=$1 AND state='confirmed'",
    )
    .bind(handle)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|(id, root)| ConfirmedBatch {
        batch_id: id.try_into().expect("32-byte batch constraint"),
        root: root.try_into().expect("32-byte root constraint"),
    }))
}

fn internal(_: sqlx::Error) -> StatusCode {
    StatusCode::INTERNAL_SERVER_ERROR
}

async fn public_batch(
    State(db): State<PgPool>,
    Path(id): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    let mut batch = [0; 32];
    hex::decode_to_slice(
        id.strip_prefix("0x").ok_or(StatusCode::BAD_REQUEST)?,
        &mut batch,
    )
    .map_err(|_| StatusCode::BAD_REQUEST)?;
    let data = sqlx::query_scalar(
        "SELECT jsonb_build_object(
 'chain_id',chain_id,'root','0x'||encode(root,'hex'),
 'transaction_hash','0x'||encode(transaction_hash,'hex'),
 'status',CASE WHEN state='halted' THEN 'delayed' ELSE state END)
 FROM proof_batches WHERE batch_id=$1",
    )
    .bind(batch.as_slice())
    .fetch_optional(&db)
    .await
    .map_err(internal)?
    .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(data))
}

async fn receipt(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, StatusCode> {
    let owner = principal(&db, &headers).await?.account_id;
    let fact = verified_fact(&db, id)
        .await
        .map_err(internal)?
        .filter(|f| f.account_id == owner && f.captured_at + Duration::days(30) > Utc::now())
        .ok_or(StatusCode::NOT_FOUND)?;
    // Never fall back to a pending response for a previously frozen, expired receipt.
    let data:Option<Value>=sqlx::query_scalar(
 "SELECT CASE WHEN state<>'confirmed' THEN
   jsonb_build_object('status',CASE WHEN state='halted' THEN 'delayed' ELSE state END)
 ELSE jsonb_build_object(
   'status',state,'reading_id',reading_id,'chain_id',chain_id,
   'registry','0x'||encode(registry,'hex'),'batch_id','0x'||encode(batch_id,'hex'),
   'transaction_hash','0x'||encode(transaction_hash,'hex'),'root','0x'||encode(root,'hex'),
   'block_hash','0x'||encode(block_hash,'hex'),'block_number',block_number,'finality_method',finality_method,
   'owner_ref','0x'||encode(owner_ref,'hex'),'salt','0x'||encode(salt,'hex'),
   'payload',payload,'policy',policy,'field_mask',field_mask,
   'siblings',ARRAY(SELECT '0x'||encode(s,'hex') FROM unnest(siblings) WITH ORDINALITY AS x(s,i) ORDER BY i))
 END FROM batch_members JOIN proof_batches USING(batch_id)
 WHERE reading_id=$1 AND evidence_handle=$2 AND expires_at>clock_timestamp()")
 .bind(id).bind(fact.evidence_handle).fetch_optional(&db).await.map_err(internal)?;
    let body = match data {
        Some(data) => data,
        None => {
            let assigned: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM proof_references WHERE evidence_handle=$1)",
            )
            .bind(fact.evidence_handle)
            .fetch_one(&db)
            .await
            .map_err(internal)?;
            if assigned {
                return Err(StatusCode::NOT_FOUND);
            }
            json!({"status":"waiting"})
        }
    };
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(body)))
}
