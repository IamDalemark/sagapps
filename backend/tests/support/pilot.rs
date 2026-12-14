use axum::{
    Router,
    body::{Body, to_bytes},
    http::Request,
};
use chrono::{DateTime, Utc};
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use sagapps::platform::policy::canonical_json;
use sagapps::platform::policy::{ManualClock, SyntheticPilot};
use serde_json::{Value, json};
use sha3::{Digest, Sha3_256};
use sqlx::PgPool;
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;

pub struct Device {
    installation: Uuid,
    pub account: Uuid,
    pub token: String,
    key: SigningKey,
}
impl Device {
    pub async fn seed(db: &PgPool) -> Self {
        let key = SigningKey::random(&mut rand::rngs::OsRng);
        let account = Uuid::new_v4();
        let installation = Uuid::new_v4();
        let token = Uuid::new_v4().to_string();
        let mut tx = db.begin().await.unwrap();
        sqlx::query("INSERT INTO accounts(id,email,password_hash,verified_at) VALUES ($1,$2,'fixture',now())").bind(account).bind(format!("{account}@example.test")).execute(&mut *tx).await.unwrap();
        sagapps::modules::identity::roles::allocate(&mut tx, account)
            .await
            .unwrap();
        sqlx::query("INSERT INTO installations VALUES ($1,$2,$3)")
            .bind(installation)
            .bind(account)
            .bind(key.verifying_key().to_encoded_point(true).as_bytes())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO sessions (id,account_id,family_id,authenticated_at,access_hash,refresh_hash) VALUES ($1,$2,$3,now(),$4,$5)")
            .bind(Uuid::new_v4()).bind(account).bind(Uuid::new_v4()).bind(Sha3_256::digest(&token).as_slice()).bind(Uuid::new_v4().as_bytes().as_slice()).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        Self {
            key,
            token,
            account,
            installation,
        }
    }
    fn payload(&self, at: DateTime<Utc>) -> Value {
        json!({"reading_id":Uuid::new_v4(),"installation_id":self.installation,"consent_revision":1,"captured_at":at.to_rfc3339(),
          "cell":CELL,"accuracy_m":12,"carrier":"Globe","radio":"unknown","context":"unknown","automatic":false,
          "outcome":"no_service","signal_type":null,"signal_dbm":null,"download_kbps":null,"upload_kbps":null,"latency_ms":null,
          "probe_id":null,"null_reason":"no_service","outage_seconds":30})
    }
    fn sign(&self, payload: Value) -> Value {
        let signature: Signature = self.key.sign(canonical_json(&payload).unwrap().as_bytes());
        json!({"payload":payload,"signature":hex::encode(signature.to_der().as_bytes())})
    }
    pub fn offline(&self, at: DateTime<Utc>) -> Value {
        json!({"items":[self.sign(self.payload(at))]})
    }

    pub async fn consent(&self, app: &Router, revision: i64, manual: bool) {
        let result=call(app,"PUT","/me/consents",Some(&self.token),Some(json!({
            "manual":manual,"background":false,"probes":false,"revision":revision,"policy_version":"pilot-v1"
        })),200).await;
        assert_eq!(result["manual"], manual);
    }
}

pub const CELL: &str = "8868752039fffff";
pub const AREA: &str = "876875203ffffff";

pub fn clock(at: DateTime<Utc>) -> Arc<ManualClock> {
    let clock = SyntheticPilot::load("synthetic", include_str!("../../../fixtures/pilot.json"))
        .unwrap()
        .clock();
    clock.set(at);
    Arc::new(clock)
}

pub struct Pilot {
    pub db: PgPool,
    root: PgPool,
    schema: String,
}
impl Pilot {
    pub async fn new() -> Self {
        let root = super::support::database().await;
        let schema = format!("journey_{}", Uuid::new_v4().simple());
        sqlx::query(&format!("CREATE SCHEMA {schema}"))
            .execute(&root)
            .await
            .unwrap();
        let options = root
            .connect_options()
            .as_ref()
            .clone()
            .options([("search_path", schema.as_str())]);
        let db = PgPool::connect_with(options).await.unwrap();
        sqlx::migrate!().run(&db).await.unwrap();
        Self { db, root, schema }
    }
    pub async fn close(self) {
        self.db.close().await;
        sqlx::query(&format!("DROP SCHEMA {} CASCADE", self.schema))
            .execute(&self.root)
            .await
            .unwrap();
    }
}

pub async fn call(
    app: &Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
    expected: u16,
) -> Value {
    let mut req = Request::builder().method(method).uri(format!("/v1{path}"));
    if let Some(token) = token {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    if body.is_some() {
        req = req
            .header("content-type", "application/json")
            .header("idempotency-key", Uuid::new_v4().to_string());
    }
    let res = app
        .clone()
        .oneshot(
            req.body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1_000_000).await.unwrap();
    assert_eq!(
        status,
        expected,
        "{path} {}",
        String::from_utf8_lossy(&bytes)
    );
    if path.ends_with("/csv") {
        return json!(String::from_utf8(bytes.to_vec()).unwrap());
    }
    serde_json::from_slice(&bytes).unwrap()
}

pub async fn replay(db: &PgPool) {
    sqlx::query("UPDATE outbox_deliveries SET completed_at=NULL,available_at=now()")
        .execute(db)
        .await
        .unwrap();
}
