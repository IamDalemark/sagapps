use super::{internal, sessions::principal};
use crate::platform::{
    http::Input,
    idempotency::{self, Error, Kind, Outcome, Request},
};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

pub(super) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/admin/buyer-grants", post(buyer))
        .route("/admin/pilot-enrollments", post(enroll))
}

pub async fn require(db: &PgPool, id: Uuid, role: &str) -> Result<(), StatusCode> {
    let granted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM role_grants WHERE account_id=$1 AND role=$2)",
    )
    .bind(id)
    .bind(role)
    .fetch_one(db)
    .await
    .map_err(internal)?;
    granted.then_some(()).ok_or(StatusCode::FORBIDDEN)
}

pub async fn seed(db: &PgPool, id: Uuid) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    sqlx::query("SELECT id FROM accounts WHERE id=$1 AND verified_at IS NOT NULL FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    let result = sqlx::query(
        "INSERT INTO role_grants(account_id,role) VALUES ($1,'operator') ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() > 0 {
        sqlx::query("INSERT INTO operator_audit (id,actor_id,action,reason) VALUES ($1,$2,'seed.operator','local configuration')")
            .bind(Uuid::new_v4()).bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    account_id: Uuid,
}

async fn buyer(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Input(grant): Input<Grant>,
) -> Result<Json<Value>, StatusCode> {
    grant_role(&db, &headers, grant.account_id, "buyer").await
}
async fn enroll(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Input(grant): Input<Grant>,
) -> Result<Json<Value>, StatusCode> {
    grant_role(&db, &headers, grant.account_id, "pilot").await
}

pub async fn allocate(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    target: Uuid,
) -> Result<(), Error> {
    // Serialize the free-slot search. The database also bounds the slot space.
    sqlx::query("SELECT pg_advisory_xact_lock(103,1)")
        .execute(&mut **tx)
        .await?;
    let slot=sqlx::query("INSERT INTO pilot_enrollments(account_id,slot)
        SELECT $1,s FROM generate_series(1,100) s WHERE NOT EXISTS(SELECT FROM pilot_enrollments WHERE slot=s)
        ORDER BY s LIMIT 1 ON CONFLICT(account_id) DO NOTHING").bind(target).execute(&mut **tx).await?;
    if slot.rows_affected() == 0 {
        return Err(Error::Conflict);
    }
    Ok(())
}

async fn grant_role(
    db: &PgPool,
    headers: &HeaderMap,
    target: Uuid,
    role: &'static str,
) -> Result<Json<Value>, StatusCode> {
    let actor = principal(db, headers).await?.account_id;
    let key = headers
        .get("idempotency-key")
        .and_then(|k| k.to_str().ok())
        .ok_or(StatusCode::BAD_REQUEST)?;
    let result=idempotency::execute(db,Request{caller:actor,key,operation:role,body:target.as_bytes(),kind:Kind::Json},
        move |tx| Box::pin(async move{
            if actor==target{return Ok(false);}
            Ok(sqlx::query("SELECT 1 FROM role_grants WHERE account_id=$1 AND role='operator' FOR SHARE").bind(actor).fetch_optional(&mut **tx).await?.is_some())
        }),
        move |tx| Box::pin(async move{
            let verified=sqlx::query("SELECT 1 FROM accounts WHERE id=$1 AND verified_at IS NOT NULL FOR UPDATE").bind(target).fetch_optional(&mut **tx).await?;
            if verified.is_none(){return Err(Error::Forbidden);}
            if role=="pilot"{allocate(tx,target).await?;}else{
                let added=sqlx::query("INSERT INTO role_grants(account_id,role) VALUES ($1,$2) ON CONFLICT DO NOTHING").bind(target).bind(role).execute(&mut **tx).await?;
                if added.rows_affected()==0{return Err(Error::Conflict);}
            }
            let audit=Uuid::new_v4();
            sqlx::query("INSERT INTO operator_audit(id,actor_id,action,reason) VALUES ($1,$2,$3,'approved pilot access')")
                .bind(audit).bind(actor).bind(format!("grant.{role}")).execute(&mut **tx).await?;
            Ok(Outcome{resource_id:audit,response:None})
        })).await.map_err(StatusCode::from)?;
    Ok(Json(json!({"grant_id":result.resource_id})))
}
