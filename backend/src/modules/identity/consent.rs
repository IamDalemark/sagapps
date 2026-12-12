use super::{internal, sessions::principal};
use crate::platform::{
    http::Input,
    idempotency::{self, Error, Kind, Outcome, Request},
    outbox,
};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{post, put},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

pub(super) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/me/installations", post(register))
        .route("/me/consents", put(update))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Device {
    public_key: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    manual: bool,
    background: bool,
    probes: bool,
    revision: i64,
    policy_version: String,
}

#[derive(sqlx::FromRow)]
pub struct CollectionGrant {
    pub public_key: Vec<u8>,
    pub background: bool,
    pub probes: bool,
}

pub async fn collection_grant(
    db: &PgPool,
    account: Uuid,
    installation: Uuid,
    revision: i64,
) -> Result<Option<CollectionGrant>, sqlx::Error> {
    sqlx::query_as("SELECT i.public_key,c.background,c.probes FROM installations i JOIN pilot_enrollments p USING(account_id)
        JOIN consent_revisions c USING(account_id) WHERE i.account_id=$1 AND i.id=$2
        AND c.revision=$3 AND c.manual AND c.revision=(SELECT max(revision) FROM consent_revisions WHERE account_id=$1)")
        .bind(account).bind(installation).bind(revision).fetch_optional(db).await
}

pub(super) async fn current(db: &PgPool, account: Uuid) -> Result<Value, StatusCode> {
    let state=sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('manual',manual,'background',background,'probes',probes,'revision',revision)
        FROM consent_revisions WHERE account_id=$1 ORDER BY revision DESC LIMIT 1").bind(account).fetch_optional(db).await.map_err(internal)?;
    Ok(state
        .unwrap_or_else(|| json!({"revision":0,"manual":false,"background":false,"probes":false})))
}

fn key(headers: &HeaderMap) -> Result<&str, StatusCode> {
    headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .ok_or(StatusCode::BAD_REQUEST)
}

async fn register(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Input(device): Input<Device>,
) -> Result<Json<Value>, StatusCode> {
    let owner = principal(&db, &headers).await?;
    let id = owner.account_id;
    let bytes = hex::decode(&device.public_key).map_err(|_| StatusCode::BAD_REQUEST)?;
    if bytes.len() != 33 || p256::PublicKey::from_sec1_bytes(&bytes).is_err() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let result=idempotency::execute(&db,Request{caller:id,key:key(&headers)?,operation:"register-installation",body:device.public_key.as_bytes(),kind:Kind::Json},
        move |tx| Box::pin(async move{
            Ok(sqlx::query("SELECT 1 FROM pilot_enrollments WHERE account_id=$1 FOR SHARE").bind(id).fetch_optional(&mut **tx).await?.is_some())
        }),
        move |tx| Box::pin(async move{
            let installation:Uuid=sqlx::query_scalar("INSERT INTO installations(id,account_id,public_key) VALUES ($1,$2,$3)
                ON CONFLICT(public_key) DO UPDATE SET public_key=EXCLUDED.public_key WHERE installations.account_id=EXCLUDED.account_id RETURNING id")
                .bind(Uuid::new_v4()).bind(id).bind(bytes).fetch_optional(&mut **tx).await?.ok_or(Error::Conflict)?;
            Ok(Outcome{resource_id:installation,response:None})
        })).await.map_err(StatusCode::from)?;
    Ok(Json(json!({"installation_id":result.resource_id})))
}

async fn update(
    State(db): State<PgPool>,
    headers: HeaderMap,
    Input(choice): Input<Choice>,
) -> Result<Json<Value>, StatusCode> {
    let id = principal(&db, &headers).await?.account_id;
    if choice.revision < 0
        || choice.policy_version != "pilot-v1"
        || choice.background && !choice.manual
        || choice.probes && !choice.background
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let bytes = serde_json::to_vec(&choice).map_err(internal)?;
    let enable = choice.manual;
    idempotency::execute(&db,Request{caller:id,key:key(&headers)?,operation:"consents",body:&bytes,kind:Kind::Json},
        move |tx|Box::pin(async move{
            // Serialize revisions even when there has never been a consent row.
            let enrolled:Option<bool>=sqlx::query_scalar("SELECT EXISTS(SELECT FROM pilot_enrollments WHERE account_id=$1) FROM accounts WHERE id=$1 FOR UPDATE")
                .bind(id).fetch_optional(&mut **tx).await?;
            Ok(enrolled.is_some_and(|allowed|allowed||!enable))
        }),
        move |tx|Box::pin(async move{
            let revision:i64=sqlx::query_scalar("SELECT coalesce(max(revision),0) FROM consent_revisions WHERE account_id=$1")
                .bind(id).fetch_one(&mut **tx).await?;
            if revision!=choice.revision{return Err(Error::Conflict);}
            let next=revision+1;
            sqlx::query("INSERT INTO consent_revisions(account_id,revision,manual,background,probes,policy_version) VALUES ($1,$2,$3,$4,$5,$6)")
                .bind(id).bind(next).bind(choice.manual).bind(choice.background).bind(choice.probes).bind(choice.policy_version).execute(&mut **tx).await?;
            let event=outbox::publish(tx,"ConsentChanged",&format!("{id}/{next}"),&json!({"version":1,"account_id":id,"revision":next})).await?;
            Ok(Outcome{resource_id:event,response:None})
        })).await.map_err(StatusCode::from)?;
    // A historical replay must never make an old opt-in appear active again.
    Ok(Json(current(&db, id).await?))
}
