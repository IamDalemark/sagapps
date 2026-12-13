use super::support;

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use sagapps::modules::{identity::roles, measurements::probes::sample_health};
use serde_json::{Value, json};
use sha3::{Digest, Sha3_256};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

struct Device {
    db: PgPool,
    account: Uuid,
    installation: Uuid,
    token: String,
}

impl Device {
    async fn new() -> Self {
        let db = support::database().await;
        let account = Uuid::new_v4();
        let installation = Uuid::new_v4();
        let token = Uuid::new_v4().to_string();
        let mut tx = db.begin().await.unwrap();
        sqlx::query("INSERT INTO accounts(id,email,password_hash,verified_at) VALUES ($1,$2,'synthetic',now())")
            .bind(account).bind(format!("{account}@example.test")).execute(&mut *tx).await.unwrap();
        roles::allocate(&mut tx, account).await.unwrap();
        sqlx::query("INSERT INTO sessions(id,account_id,family_id,access_hash,refresh_hash,authenticated_at)
            VALUES ($1,$2,$1,$3,$4,now())")
            .bind(Uuid::new_v4()).bind(account).bind(Sha3_256::digest(&token).as_slice())
            .bind(Sha3_256::digest(account.as_bytes()).as_slice()).execute(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO installations(id,account_id,public_key) VALUES ($1,$2,$3)")
            .bind(installation)
            .bind(account)
            .bind(
                rand::random::<[u8; 32]>()
                    .into_iter()
                    .chain([1])
                    .collect::<Vec<_>>(),
            )
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO consent_revisions(account_id,revision,manual,background,probes,policy_version)
            VALUES ($1,1,true,true,true,'pilot-v1')")
            .bind(account).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        Self {
            db,
            account,
            installation,
            token,
        }
    }

    async fn send(&self, path: &str, body: Option<Vec<u8>>, key: &str) -> (StatusCode, Vec<u8>) {
        let request = Request::builder()
            .method(if body.is_some() { "POST" } else { "GET" })
            .uri(format!("/v1/probes{path}"))
            .header("authorization", format!("Bearer {}", self.token))
            .header(
                "content-type",
                if path.is_empty() {
                    "application/json"
                } else {
                    "application/octet-stream"
                },
            )
            .header("idempotency-key", key)
            .body(Body::from(body.unwrap_or_default()))
            .unwrap();
        let response = sagapps::application(self.db.clone())
            .oneshot(request)
            .await
            .unwrap();
        if response.status().is_success() {
            assert!(
                response.headers()["cache-control"]
                    .to_str()
                    .unwrap()
                    .contains("no-store")
            );
        }
        (
            response.status(),
            to_bytes(response.into_body(), 600000)
                .await
                .unwrap()
                .to_vec(),
        )
    }

    async fn start(&self, key: &str, automatic: bool) -> (StatusCode, Value) {
        let body =
            json!({"installation_id":self.installation,"consent_revision":1,"automatic":automatic});
        let (status, data) = self
            .send("", Some(body.to_string().into_bytes()), key)
            .await;
        (status, serde_json::from_slice(&data).unwrap())
    }

    async fn download(&self, id: Uuid) -> Vec<u8> {
        let ping = format!("/{id}/ping");
        let download = format!("/{id}/download");
        assert_eq!(self.send(&download, None, "").await.0, 409);
        for _ in 0..3 {
            assert_eq!(self.send(&ping, None, "").await.0, 204);
        }
        assert_eq!(self.send(&ping, None, "").await.0, 409);
        let (status, bytes) = self.send(&download, None, "").await;
        assert_eq!(status, 200);
        assert_eq!(bytes.len(), 524288);
        assert_eq!(self.send(&download, None, "").await.0, 409);
        bytes
    }

    async fn cleanup(self) {
        sqlx::query("DELETE FROM accounts WHERE id=$1")
            .bind(self.account)
            .execute(&self.db)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn authenticated_probe_is_bounded_and_persists_receipt() {
    let d = Device::new().await;
    sample_health(&d.db).await.unwrap();
    let (status, data) = d.start("start", false).await;
    assert_eq!(status, 200);
    assert_eq!(data, d.start("start", false).await.1);
    let id: Uuid = serde_json::from_value(data["probe_id"].clone()).unwrap();
    let other = Device::new().await;
    assert_eq!(other.send(&format!("/{id}/ping"), None, "").await.0, 403);
    other.cleanup().await;
    let bytes = d.download(id).await;
    assert!(bytes.windows(2).any(|b| b[0] != b[1]));
    let upload = format!("/{id}/upload");
    let (status, receipt) = d.send(&upload, Some(vec![9; 131072]), "upload").await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_slice::<Value>(&receipt).unwrap()["received_bytes"],
        131072
    );
    assert_eq!(
        d.send(&upload, Some(vec![9; 131072]), "second").await.0,
        409
    );
    assert_eq!(
        d.send(&upload, Some(vec![9; 131072]), "upload").await.0,
        409
    );
    let valid:bool=sqlx::query_scalar("SELECT cardinality(pings)=3 AND download_bytes=524288 AND upload_bytes=131072 AND uploaded_at>=downloaded_at
        AND EXISTS(SELECT FROM probe_health WHERE healthy) FROM probe_sessions WHERE id=$1")
        .bind(id).fetch_one(&d.db).await.unwrap();
    assert!(valid);
    d.cleanup().await;
}

#[tokio::test]
async fn consent_and_quota_checked_even_when_a_session_is_abandoned() {
    let mut d = Device::new().await;
    let (status, data) = d.start("first", true).await;
    assert_eq!(status, 200);
    assert_eq!(d.start("again", true).await.0, 429);
    let id = data["probe_id"].as_str().unwrap();
    sqlx::query(
        "INSERT INTO consent_revisions(account_id,revision,manual,background,probes,policy_version)
         VALUES ($1,2,true,false,false,'pilot-v1')",
    )
    .bind(d.account)
    .execute(&d.db)
    .await
    .unwrap();
    assert_eq!(d.send(&format!("/{id}/ping"), None, "").await.0, 403);
    assert_eq!(d.start("stale", false).await.0, 403);
    d.token.clear();
    assert_eq!(d.start("unauthorized", false).await.0, 401);
    d.cleanup().await;
}

#[tokio::test]
async fn expired_short_and_oversized_probes_never_produce_receipts() {
    let d = Device::new().await;
    let mut prior = Vec::new();
    for n in [131071, 131073] {
        let (_, data) = d.start(&n.to_string(), false).await;
        let id = serde_json::from_value(data["probe_id"].clone()).unwrap();
        let bytes = d.download(id).await;
        assert_ne!(prior, bytes);
        prior = bytes;
        assert!(
            d.send(&format!("/{id}/upload"), Some(vec![0; n]), "payload")
                .await
                .0
                .is_client_error()
        );
    }
    let (_, data) = d.start("expired", false).await;
    let id: Uuid = serde_json::from_value(data["probe_id"].clone()).unwrap();
    sqlx::query("UPDATE probe_sessions SET started_at=now()-interval '16 seconds' WHERE id=$1")
        .bind(id)
        .execute(&d.db)
        .await
        .unwrap();
    assert_eq!(d.send(&format!("/{id}/ping"), None, "").await.0, 409);
    for n in 4..=7 {
        assert_eq!(d.start(&n.to_string(), false).await.0, 200);
    }
    assert_eq!(d.start("limit", false).await.0, 429);
    d.cleanup().await;
}
