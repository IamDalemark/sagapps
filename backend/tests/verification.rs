mod support;

use chrono::{DateTime, Duration, Utc};
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use sagapps::{
    modules::verification::process_next,
    platform::{
        outbox,
        policy::{Clock, canonical_json, keccak256, manila_band, parent_area},
    },
};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

struct TestClock(DateTime<Utc>);

impl Clock for TestClock {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
}

struct Phone {
    account: Uuid,
    installation: Uuid,
    key: SigningKey,
}

impl Phone {
    async fn new(db: &PgPool) -> Self {
        let phone = Self {
            account: Uuid::new_v4(),
            installation: Uuid::new_v4(),
            key: SigningKey::random(&mut rand::rngs::OsRng),
        };
        let mut tx = db.begin().await.unwrap();
        sqlx::query("INSERT INTO accounts(id,email,password_hash,verified_at) VALUES ($1,$2,'fixture',now())")
            .bind(phone.account).bind(format!("{}@example.test", phone.account))
            .execute(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO installations(id,account_id,public_key) VALUES ($1,$2,$3)")
            .bind(phone.installation)
            .bind(phone.account)
            .bind(phone.key.verifying_key().to_encoded_point(true).as_bytes())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO consent_revisions(account_id,revision,manual,background,probes,policy_version)
                     VALUES ($1,1,true,false,false,'pilot-v1')")
            .bind(phone.account).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        phone
    }

    fn outage(&self, captured: DateTime<Utc>) -> Value {
        json!({
            "reading_id":Uuid::new_v4(),"installation_id":self.installation,"consent_revision":1,
            "captured_at":captured,"cell":"886875202bfffff","accuracy_m":12,"carrier":"Globe",
            "radio":"unknown","context":"unknown","automatic":false,"outcome":"no_service",
            "signal_type":null,"signal_dbm":null,"download_kbps":null,"upload_kbps":null,
            "latency_ms":null,"probe_id":null,"null_reason":"no_service","outage_seconds":30
        })
    }

    fn measured(&self, captured: DateTime<Utc>, download: u32, upload: u32) -> Value {
        let mut payload = self.outage(captured);
        payload["outcome"] = json!("measured");
        payload["outage_seconds"] = Value::Null;
        payload["null_reason"] = json!("signal_unavailable");
        payload["probe_id"] = json!(Uuid::new_v4());
        payload["download_kbps"] = json!(download);
        payload["upload_kbps"] = json!(upload);
        payload["latency_ms"] = json!(100);
        payload
    }

    async fn accepted(
        &self,
        db: &PgPool,
        payload: Value,
        received: DateTime<Utc>,
        signed: bool,
    ) -> (Uuid, Uuid) {
        let mut tx = db.begin().await.unwrap();
        let id: Uuid = serde_json::from_value(payload["reading_id"].clone()).unwrap();
        let captured: DateTime<Utc> =
            serde_json::from_value(payload["captured_at"].clone()).unwrap();
        let cell = payload["cell"].as_str().unwrap();
        let area = parent_area(cell.parse().unwrap()).unwrap().to_string();
        let signature: Signature = self.key.sign(canonical_json(&payload).unwrap().as_bytes());
        let der = if signed {
            signature.to_der().as_bytes().to_vec()
        } else {
            vec![0]
        };
        sqlx::query(
            "INSERT INTO readings(id,account_id,installation_id,captured_at,received_at,cell,
                area,carrier,context,band,outcome,digest,payload,signature)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
        )
        .bind(id)
        .bind(self.account)
        .bind(self.installation)
        .bind(captured)
        .bind(received)
        .bind(cell)
        .bind(area)
        .bind(payload["carrier"].as_str())
        .bind(payload["context"].as_str())
        .bind(manila_band(captured) as i16)
        .bind(payload["outcome"].as_str())
        .bind(keccak256(&payload).unwrap())
        .bind(&payload)
        .bind(der)
        .execute(&mut *tx)
        .await
        .unwrap();
        if let Some(probe) = payload["probe_id"].as_str() {
            self.receipt(&mut tx, probe.parse().unwrap(), id, captured, true)
                .await;
        }
        let event = outbox::publish(
            &mut tx,
            "ReadingAccepted",
            &id.to_string(),
            &json!({"version":1,"reading_id":id}),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        (id, event)
    }

    async fn receipt(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        probe: Uuid,
        reading: Uuid,
        captured: DateTime<Utc>,
        healthy: bool,
    ) {
        sqlx::query(
            "INSERT INTO probe_sessions(id,account_id,installation_id,consent_revision,automatic,
                started_at,pings,downloaded_at,download_bytes,upload_started_at,uploaded_at,upload_bytes,reading_id)
             VALUES ($1,$2,$3,1,false,$4-interval '12 seconds',
                 ARRAY[$4-interval '11 seconds',$4-interval '10 seconds',$4-interval '9 seconds'],
                 $4-interval '8 seconds',524288,$4-interval '4 seconds',$4,131072,$5)",
        ).bind(probe).bind(self.account).bind(self.installation).bind(captured).bind(reading)
        .execute(&mut **tx).await.unwrap();
        sqlx::query("INSERT INTO probe_health(sampled_at,elapsed_ms,healthy) VALUES ($1,5,$2) ON CONFLICT DO NOTHING")
            .bind(captured-Duration::seconds(13)).bind(healthy).execute(&mut **tx).await.unwrap();
    }

    async fn cleanup(&self, db: &PgPool) {
        sqlx::query("DELETE FROM accounts WHERE id=$1")
            .bind(self.account)
            .execute(db)
            .await
            .unwrap();
    }
}

async fn drain(db: &PgPool, clock: &TestClock) {
    while process_next(db, clock).await.unwrap() {}
}

#[tokio::test]
async fn screens_versioned_events_and_records_one_initial_decision() {
    let db = support::database().await;
    let phone = Phone::new(&db).await;
    let at = "2026-09-10T04:21:00Z".parse::<DateTime<Utc>>().unwrap();
    let received = at + Duration::minutes(10);
    let clock = TestClock(received);
    let (good, event) = phone.accepted(&db, phone.outage(at), received, true).await;
    let mut bad_shape = phone.outage(at);
    bad_shape["outage_seconds"] = json!(29);
    let invalid = phone.accepted(&db, bad_shape, received, true).await.0;
    let bad_signature = phone
        .accepted(&db, phone.outage(at), received, false)
        .await
        .0;
    let valid_probe = phone
        .accepted(&db, phone.measured(at, 599, 250), received, true)
        .await
        .0;
    let inconsistent = at + Duration::minutes(3);
    let bad_probe = phone
        .accepted(&db, phone.measured(inconsistent, 599, 500), received, true)
        .await
        .0;
    let unhealthy = at + Duration::minutes(6);
    let unhealthy_probe = phone
        .accepted(&db, phone.measured(unhealthy, 599, 250), received, true)
        .await
        .0;
    sqlx::query("UPDATE probe_health SET healthy=false WHERE sampled_at=$1")
        .bind(unhealthy - Duration::seconds(13))
        .execute(&db)
        .await
        .unwrap();
    let overlapping = at + Duration::minutes(9);
    let overlap_probe = phone
        .accepted(&db, phone.measured(overlapping, 599, 250), received, true)
        .await
        .0;
    let nearby = overlapping + Duration::seconds(5);
    phone
        .accepted(&db, phone.measured(nearby, 599, 250), received, true)
        .await;
    drain(&db, &clock).await;

    for (id, captured, expected_state, expected_reason) in [
        (good, at, "pending", "awaiting_corroboration"),
        (invalid, at, "rejected", "invalid_observation"),
        (bad_signature, at, "rejected", "invalid_signature"),
        (valid_probe, at, "pending", "awaiting_corroboration"),
        (
            bad_probe,
            inconsistent,
            "flagged",
            "inconsistent_probe_receipt",
        ),
        (unhealthy_probe, unhealthy, "flagged", "endpoint_unhealthy"),
        (
            overlap_probe,
            overlapping,
            "flagged",
            "overlapping_or_repeated_probe",
        ),
    ] {
        let (state, reason, deadline) = sqlx::query_as::<_, (String, String, DateTime<Utc>)>(
            "SELECT state,reason,deadline FROM decisions WHERE reading_id=$1",
        )
        .bind(id)
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(
            (state.as_str(), reason.as_str()),
            (expected_state, expected_reason)
        );
        assert_eq!(deadline, captured + Duration::hours(72));
    }

    sqlx::query(
        "UPDATE outbox_deliveries SET completed_at=NULL,available_at=now() WHERE event_id=$1",
    )
    .bind(event)
    .execute(&db)
    .await
    .unwrap();
    drain(&db, &clock).await;
    let versions: Vec<i64> =
        sqlx::query_scalar("SELECT revision FROM decision_history WHERE reading_id=$1")
            .bind(good)
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(versions, [1]);
    phone.cleanup(&db).await;
    sqlx::query("DELETE FROM probe_health WHERE sampled_at=ANY($1)")
        .bind(
            [at, inconsistent, unhealthy, overlapping, nearby]
                .map(|instant| instant - Duration::seconds(13)),
        )
        .execute(&db)
        .await
        .unwrap();
}
