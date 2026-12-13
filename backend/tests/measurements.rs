#[path = "measurements/probes.rs"]
mod probe_tests;
mod support;
use axum::{
    Router,
    body::{Body, to_bytes},
    http::Request,
};
use chrono::{Duration, Utc};
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use sagapps::platform::policy::canonical_json;
use serde_json::{Value, json};
use sha3::{Digest, Sha3_256};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

struct Device {
    installation: Uuid,
    account: Uuid,
    token: String,
    key: SigningKey,
}
impl Device {
    async fn seed(db: &PgPool) -> Self {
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
        sqlx::query("INSERT INTO consent_revisions(account_id,revision,manual,background,probes,policy_version) VALUES ($1,1,true,false,false,'pilot-v1')").bind(account).execute(&mut *tx).await.unwrap();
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
    fn payload(&self) -> Value {
        json!({"reading_id":Uuid::new_v4(),"installation_id":self.installation,"consent_revision":1,"captured_at":Utc::now().to_rfc3339(),
          "cell":"886875202bfffff","accuracy_m":12,"carrier":"Globe","radio":"unknown","context":"unknown","automatic":false,
          "outcome":"no_service","signal_type":null,"signal_dbm":null,"download_kbps":null,"upload_kbps":null,"latency_ms":null,
          "probe_id":null,"null_reason":"no_service","outage_seconds":30})
    }
    fn sign(&self, payload: Value) -> Value {
        let signature: Signature = self.key.sign(canonical_json(&payload).unwrap().as_bytes());
        json!({"payload":payload,"signature":hex::encode(signature.to_der().as_bytes())})
    }
    async fn call(&self, app: &Router, body: Value, status: u16) -> Value {
        self.send(
            app,
            &Uuid::new_v4().to_string(),
            json!({"items":body}).to_string(),
            status,
        )
        .await
    }
    async fn send(&self, app: &Router, key: &str, body: String, status: u16) -> Value {
        let req = Request::post("/v1/readings")
            .header("Content-Type", "application/json")
            .header("authorization", format!("Bearer {}", self.token))
            .header("idempotency-key", key)
            .body(Body::from(body))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status().as_u16(), status);
        serde_json::from_slice(&to_bytes(res.into_body(), 65536).await.unwrap()).unwrap()
    }
    async fn cleanup(&self, db: &PgPool) {
        sqlx::query("DELETE FROM accounts WHERE id=$1")
            .bind(self.account)
            .execute(db)
            .await
            .unwrap();
    }

    async fn history(&self, app: &Router, query: &str, status: u16) -> Value {
        let req = Request::get(format!("/v1/me/readings{query}"))
            .header("authorization", format!("Bearer {}", self.token))
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status().as_u16(), status);
        serde_json::from_slice(&to_bytes(res.into_body(), 65536).await.unwrap()).unwrap()
    }
}

#[tokio::test]
async fn mixed_batch_keeps_only_valid_signed_observations() {
    let db = support::database().await;
    let app = sagapps::application(db.clone());
    let phone = Device::seed(&db).await;
    let mut items = vec![phone.sign(phone.payload())];
    let mut reasons = Vec::new();
    for (k, v, reason) in [
        ("latitude", json!(11), "invalid_shape"),
        ("signal_dbm", json!(0), "invalid_signal"),
        ("outage_seconds", json!(29), "invalid_metrics"),
        ("accuracy_m", json!(101), "invalid_context"),
        ("accuracy_m", json!(12.5), "invalid_shape"),
        ("cell", json!("8868752031fffff"), "ineligible"),
        ("automatic", json!(true), "consent_required"),
        ("consent_revision", json!(2), "ineligible"),
        (
            "captured_at",
            json!(Utc::now() - Duration::hours(49)),
            "outside_window",
        ),
        (
            "captured_at",
            json!(Utc::now() + Duration::minutes(6)),
            "outside_window",
        ),
        ("download_kbps", json!(0), "invalid_metrics"),
        ("installation_id", json!(Uuid::new_v4()), "ineligible"),
    ] {
        let mut p = phone.payload();
        p[k] = v;
        items.push(phone.sign(p));
        reasons.push(reason);
    }
    let mut tampered = phone.sign(phone.payload());
    tampered["payload"]["carrier"] = json!("Smart");
    items.push(tampered);
    reasons.push("invalid_signature");
    let mut missing_null = phone.payload();
    missing_null.as_object_mut().unwrap().remove("probe_id");
    items.push(phone.sign(missing_null));
    reasons.push("invalid_shape");
    let mut unknown_envelope_field = phone.sign(phone.payload());
    unknown_envelope_field["longitude"] = json!(122);
    items.push(unknown_envelope_field);
    reasons.push("invalid_shape");
    let reply = phone.call(&app, json!(items), 200).await;
    assert_eq!(reply["items"][0]["status"], "accepted");
    for (index, reason) in reasons.into_iter().enumerate() {
        let index = index + 1;
        assert_eq!(reply["items"][index]["status"], "rejected");
        assert_eq!(reply["items"][index]["reason"], reason);
        assert_eq!(
            reply["items"][index]["reading_id"],
            items[index]["payload"]["reading_id"]
        );
    }
    assert!(!reply.to_string().contains("latitude"));
    phone.call(&app, json!([]), 400).await;
    phone
        .call(&app, json!(vec![items[0].clone(); 21]), 400)
        .await;
    let duplicate_name = phone
        .sign(phone.payload())
        .to_string()
        .replace(r#""accuracy_m":12"#, r#""accuracy_m":13,"accuracy_m":12"#);
    let valid = phone.sign(phone.payload());
    let body = format!(r#"{{"items":[{duplicate_name},{valid}]}}"#);
    let duplicate_reply = phone.send(&app, "duplicate-name", body, 200).await;
    assert_eq!(duplicate_reply["items"][0]["reason"], "invalid_shape");
    assert_eq!(duplicate_reply["items"][1]["status"], "accepted");
    phone.cleanup(&db).await;
}

#[tokio::test]
async fn concurrent_replay_returns_one_receipt_and_one_owner_history_row() {
    let db = support::database().await;
    let app = sagapps::application(db.clone());
    let phone = Device::seed(&db).await;
    let other = Device::seed(&db).await;
    let payload = phone.payload();
    let id = payload["reading_id"].as_str().unwrap();
    let body = json!({"items":[phone.sign(payload.clone())]}).to_string();
    let sent = phone.send(&app, "lost-response", body.clone(), 200);
    let retried = phone.send(&app, "lost-response", body.clone(), 200);
    let regrouped = phone.send(&app, "regrouped", body, 200);
    let (original, retry, regroup) = tokio::join!(sent, retried, regrouped);
    assert_eq!(original, retry);
    assert_eq!(original, regroup);
    assert_eq!(original["items"][0]["status"], "accepted");
    assert_eq!(
        original["items"][0]["digest"],
        sagapps::platform::policy::keccak256(&payload).unwrap()
    );
    let events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE topic='ReadingAccepted' AND business_key=$1",
    )
    .bind(id)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(events, 1);
    let mut changed = payload.clone();
    changed["accuracy_m"] = json!(14);
    assert_eq!(
        phone.call(&app, json!([phone.sign(changed)]), 200).await["items"][0]["status"],
        "conflict"
    );
    assert_eq!(
        phone.history(&app, "", 200).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let newer = phone.payload();
    phone
        .call(&app, json!([phone.sign(newer.clone())]), 200)
        .await;
    let first = phone.history(&app, "?limit=1", 200).await;
    let head = &first["items"][0];
    assert_eq!(head["reading_id"], newer["reading_id"]);
    assert_eq!(head["status"], "accepted");
    for private in [
        "account_id",
        "installation_id",
        "signature",
        "payload",
        "probe_id",
    ] {
        assert!(head.get(private).is_none());
    }
    let next = first["next_cursor"].as_str().unwrap();
    let tail = phone
        .history(&app, &format!("?limit=1&cursor={next}"), 200)
        .await;
    assert_eq!(tail["items"][0]["reading_id"], id);
    assert!(tail["next_cursor"].is_null());
    assert_eq!(other.history(&app, "", 200).await["items"], json!([]));
    assert_eq!(
        other.history(&app, &format!("?cursor={next}"), 200).await["items"],
        json!([])
    );
    phone.history(&app, "?cursor=invalid", 400).await;
    let evidence = sagapps::modules::measurements::evidence(&db, id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(evidence.account_id, phone.account);
    assert_eq!(evidence.payload, payload);
    assert!(evidence.probe.is_none());
    assert!(
        sagapps::modules::measurements::evidence(&db, Uuid::new_v4())
            .await
            .unwrap()
            .is_none()
    );
    phone.cleanup(&db).await;
    other.cleanup(&db).await;
}

#[tokio::test]
async fn completed_probe_is_consumed_once_and_incomplete_probe_rolls_back() {
    let db = support::database().await;
    let app = sagapps::application(db.clone());
    let phone = Device::seed(&db).await;
    let probe = Uuid::new_v4();
    let captured: chrono::DateTime<Utc> = sqlx::query_scalar(
        "INSERT INTO probe_sessions (
            id,account_id,installation_id,consent_revision,automatic,started_at,pings,
            downloaded_at,download_bytes,upload_started_at,uploaded_at,upload_bytes)
         VALUES ($1,$2,$3,1,false,now()-interval '6 seconds',
            ARRAY[now()-interval '5 seconds',now()-interval '4 seconds',now()-interval '3 seconds'],
            now()-interval '2 seconds',524288,now()-interval '1 second',now(),131072)
         RETURNING uploaded_at",
    )
    .bind(probe)
    .bind(phone.account)
    .bind(phone.installation)
    .fetch_one(&db)
    .await
    .unwrap();
    let mut payload = phone.payload();
    payload["outcome"] = json!("measured");
    payload["captured_at"] = json!(captured);
    payload["outage_seconds"] = Value::Null;
    payload["null_reason"] = json!("signal_unavailable");
    payload["download_kbps"] = json!(4096);
    payload["upload_kbps"] = json!(1048);
    payload["latency_ms"] = json!(120);
    payload["probe_id"] = json!(Uuid::new_v4());
    let missing = phone.sign(payload.clone());
    payload["probe_id"] = json!(probe);
    let complete = phone.sign(payload.clone());
    let reading: Uuid = serde_json::from_value(payload["reading_id"].clone()).unwrap();
    payload["reading_id"] = json!(Uuid::new_v4());
    let reused = phone.sign(payload);
    let result = phone
        .call(&app, json!([missing, complete, reused]), 200)
        .await;
    assert_eq!(result["items"][0]["reason"], "invalid_probe");
    assert_eq!(result["items"][1]["status"], "accepted");
    assert_eq!(result["items"][2]["status"], "conflict");
    let receipt = sagapps::modules::measurements::evidence(&db, reading)
        .await
        .unwrap()
        .unwrap()
        .probe
        .unwrap()
        .0;
    assert_eq!(receipt.id, probe);
    assert_eq!(receipt.pings.len(), 3);
    assert_eq!(receipt.download_bytes, 524288);
    assert_eq!(receipt.upload_bytes, 131072);
    phone.cleanup(&db).await;
}
