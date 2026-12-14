use crate::modules::identity::sessions::principal;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use chrono::{Datelike, NaiveDate, Weekday};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

type Tx = Transaction<'static, Postgres>;
const ERROR: StatusCode = StatusCode::INTERNAL_SERVER_ERROR;

pub fn routes() -> Router<PgPool> {
    Router::new()
        .route("/me/earnings", get(earnings))
        .route("/rewards/periods/{week}", get(period))
}

async fn snapshot(db: &PgPool) -> Result<Tx, StatusCode> {
    let mut tx = db.begin().await.map_err(|_| ERROR)?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await
        .map_err(|_| ERROR)?;
    Ok(tx)
}

// PostgreSQL sums bigint as numeric. Preserve all digits across JSON and JS.
async fn totals(
    tx: &mut Tx,
    owner: Option<Uuid>,
    week: Option<NaiveDate>,
) -> Result<Value, StatusCode> {
    sqlx::query_scalar("SELECT jsonb_object_agg(kind,amounts) FROM (
        SELECT kind,jsonb_build_object(
            'credited',coalesce(sum(amount_micro_sgp),0)::text,
            'open',coalesce(sum(amount_micro_sgp) FILTER(WHERE status IN ('payable','awaiting_funding')),0)::text,
            'reserved',coalesce(sum(amount_micro_sgp) FILTER(WHERE status='reserved'),0)::text,
            'paid',coalesce(sum(amount_micro_sgp) FILTER(WHERE status='paid'),0)::text,
            'reversed',coalesce(sum(amount_micro_sgp) FILTER(WHERE status='reversed'),0)::text
        ) amounts FROM (VALUES ('base'),('bonus'),('revenue')) kinds(kind)
        LEFT JOIN (SELECT d.kind,s.status,s.amount_micro_sgp FROM earning_decisions d
            JOIN reward_states s ON s.id=d.credit_id
            WHERE ($1::uuid IS NULL OR d.account_id=$1) AND ($2::date IS NULL OR d.week=$2)
        ) entries USING(kind) GROUP BY kind) grouped")
        .bind(owner).bind(week).fetch_one(&mut **tx).await.map_err(|_|ERROR)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    limit: Option<i64>,
    cursor: Option<i64>,
}

async fn earnings(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Query(page): Query<Page>,
) -> Result<impl IntoResponse, StatusCode> {
    let owner = principal(&db, &headers).await?.account_id;
    let limit = page.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) || page.cursor.is_some_and(|x| x <= 0) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut tx = snapshot(&db).await?;
    let linked: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM wallet_links WHERE account_id=$1 AND address IS NOT NULL)",
    )
    .bind(owner)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| ERROR)?;
    let mut rows:Vec<(i64,Value)>=sqlx::query_as(
        "SELECT d.sequence,jsonb_build_object('week',d.week,'kind',d.kind,
             'reason',coalesce(correction.reason,d.reason),'reading_id',d.reading_id,
             'amount_micro_sgp',coalesce(s.amount_micro_sgp,0)::text,
             'status',coalesce(s.status,'excluded'),
             'wallet_deadline',CASE WHEN s.status IN ('payable','awaiting_funding') THEN s.wallet_deadline END,
             'proof_pending',coalesce(s.status IN ('payable','awaiting_funding') AND b.state IS DISTINCT FROM 'confirmed',false))
         FROM earning_decisions d LEFT JOIN reward_states s ON s.id=d.credit_id
         LEFT JOIN ledger_entries correction ON correction.corrects=coalesce(s.funding_entry,s.obligation_entry)
         LEFT JOIN proof_references r USING(evidence_handle)
         LEFT JOIN proof_batches b USING(batch_id)
         WHERE d.account_id=$1 AND ($2::bigint IS NULL OR d.sequence<$2)
         ORDER BY d.sequence DESC LIMIT $3")
        .bind(owner).bind(page.cursor).bind(limit+1).fetch_all(&mut *tx).await.map_err(|_|ERROR)?;
    let next = if rows.len() > limit as usize {
        rows.pop();
        rows.last().map(|r| r.0.to_string())
    } else {
        None
    };
    let items: Vec<_> = rows.into_iter().map(|(_, v)| v).collect();
    let balances = totals(&mut tx, Some(owner), None).await?;
    tx.commit().await.map_err(|_| ERROR)?;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(json!({
            "wallet_linked":linked,"totals":balances,"items":items,"next_cursor":next
        })),
    ))
}

async fn period(
    State(db): State<PgPool>,
    Path(week): Path<NaiveDate>,
) -> Result<Json<Value>, StatusCode> {
    if week.weekday() != Weekday::Mon {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut tx = snapshot(&db).await?;
    let revenue: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object('orders',count(*),'centavos',coalesce(sum(e.centavos),0)::text,
            'allocation',coalesce(sum(allocation_micro_sgp),0)::text,
            'pool',coalesce(sum(pool_micro_sgp),0)::text,
            'distributed',coalesce(sum(pool_micro_sgp-unallocated_micro_sgp),0)::text,
            'unallocated',coalesce(sum(unallocated_micro_sgp),0)::text)
         FROM revenue_pools p JOIN revenue_events e ON p.event_id=e.id WHERE e.week=$1",
    )
    .bind(week)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| ERROR)?;
    let balances = totals(&mut tx, None, Some(week)).await?;
    tx.commit().await.map_err(|_| ERROR)?;
    Ok(Json(
        json!({"week":week,"unit":"micro_test_sgp","share_percent":20,"revenue":revenue,"totals":balances}),
    ))
}
