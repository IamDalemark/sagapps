#[path = "verification/owner.rs"]
mod owner;
#[path = "verification/review.rs"]
mod review;
mod support;

use chrono::{DateTime, Duration, Utc};
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use sagapps::{
    modules::verification::{process_next, verified_fact, verified_for_area_week},
    platform::{
        outbox,
        policy::{Clock, canonical_json, keccak256, manila_band, manila_week, parent_area},
    },
};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

static TESTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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

    async fn additional_installation(&self, db: &PgPool) -> Self {
        let phone = Self {
            account: self.account,
            installation: Uuid::new_v4(),
            key: SigningKey::random(&mut rand::rngs::OsRng),
        };
        sqlx::query("INSERT INTO installations(id,account_id,public_key) VALUES ($1,$2,$3)")
            .bind(phone.installation)
            .bind(phone.account)
            .bind(phone.key.verifying_key().to_encoded_point(true).as_bytes())
            .execute(db)
            .await
            .unwrap();
        phone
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
    let _guard = TESTS.lock().await;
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

async fn pair(db: &PgPool, left: Uuid, right: Uuid) -> Option<Vec<String>> {
    sqlx::query_scalar(
        "SELECT fields FROM peer_matches WHERE first_reading_id=$1 AND second_reading_id=$2",
    )
    .bind(left.min(right))
    .bind(left.max(right))
    .fetch_optional(db)
    .await
    .unwrap()
}

#[tokio::test]
async fn late_outages_match_in_either_delivery_order() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    let start = "2026-09-11T05:21:00Z".parse::<DateTime<Utc>>().unwrap();
    for reverse in [false, true] {
        let first = Phone::new(&db).await;
        let second = Phone::new(&db).await;
        let later = start + Duration::hours(23);
        let uploaded = later + Duration::hours(47);
        let clock = TestClock(uploaded);
        let early_payload = first.outage(start);
        let late_payload = second.outage(later);
        let (early, late) = if reverse {
            let late = second.accepted(&db, late_payload, uploaded, true).await.0;
            drain(&db, &clock).await;
            let early = first.accepted(&db, early_payload, start, true).await.0;
            (early, late)
        } else {
            let early = first.accepted(&db, early_payload, start, true).await.0;
            drain(&db, &TestClock(start)).await;
            let late = second.accepted(&db, late_payload, uploaded, true).await.0;
            (early, late)
        };
        drain(&db, &clock).await;
        assert_eq!(pair(&db, early, late).await.unwrap(), ["no_service"]);
        first.cleanup(&db).await;
        second.cleanup(&db).await;
    }
}

#[tokio::test]
async fn matches_only_the_same_cohort_with_independent_accounts_and_installations() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    let first = Phone::new(&db).await;
    let second = Phone::new(&db).await;
    let same_owner = first.additional_installation(&db).await;
    let same_installation = Phone {
        account: second.account,
        installation: first.installation,
        key: first.key.clone(),
    };
    let at = "2026-09-17T05:21:00Z".parse::<DateTime<Utc>>().unwrap();
    let now = at + Duration::hours(25);
    let clock = TestClock(now);
    let subject = first.accepted(&db, first.outage(at), at, true).await.0;
    let duplicate_owner = same_owner
        .accepted(&db, same_owner.outage(at), at, true)
        .await
        .0;
    let duplicate_installation = same_installation
        .accepted(&db, same_installation.outage(at), at, true)
        .await
        .0;
    let mut excluded = vec![duplicate_owner, duplicate_installation];
    for (key, value) in [
        ("cell", json!("8868752007fffff")),
        ("carrier", json!("Smart")),
        ("context", json!("outdoor")),
        ("captured_at", json!(at + Duration::hours(6))),
        (
            "captured_at",
            json!(at + Duration::hours(24) + Duration::seconds(1)),
        ),
    ] {
        let mut payload = second.outage(at);
        payload[key] = value;
        excluded.push(second.accepted(&db, payload, now, true).await.0);
    }
    let boundary = at + Duration::hours(24);
    let valid = second
        .accepted(&db, second.outage(boundary), now, true)
        .await
        .0;
    drain(&db, &clock).await;
    assert_eq!(pair(&db, subject, valid).await.unwrap(), ["no_service"]);
    for candidate in excluded {
        assert!(pair(&db, subject, candidate).await.is_none());
    }
    first.cleanup(&db).await;
    second.cleanup(&db).await;
}

fn signal(payload: &mut Value, strength: i16) {
    payload["radio"] = json!("LTE");
    payload["signal_type"] = json!("lte_rsrp");
    payload["signal_dbm"] = json!(strength);
    payload["null_reason"] = if payload["outcome"] == "measured" {
        Value::Null
    } else {
        json!("passive")
    };
}

#[tokio::test]
async fn corroborates_signal_at_fifteen_db_and_keeps_valid_probe_speed_variation() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    let first = Phone::new(&db).await;
    let second = Phone::new(&db).await;
    let third = Phone::new(&db).await;
    let at = "2026-09-21T05:21:00Z".parse::<DateTime<Utc>>().unwrap();
    let now = at + Duration::minutes(10);
    let clock = TestClock(now);
    let mut ids = Vec::new();
    for (phone, strength) in [(&first, -90), (&second, -105), (&third, -106)] {
        let mut payload = phone.outage(at);
        payload["outcome"] = json!("signal_only");
        payload["outage_seconds"] = Value::Null;
        signal(&mut payload, strength);
        ids.push(phone.accepted(&db, payload, now, true).await.0);
    }
    let mut slow = first.measured(at, 599, 250);
    signal(&mut slow, -90);
    let slow = first.accepted(&db, slow, now, true).await.0;
    let mut fast = second.measured(at, 4096, 250);
    signal(&mut fast, -106);
    let fast = second.accepted(&db, fast, now, true).await.0;
    let suspect = third
        .accepted(&db, third.measured(at, 4096, 500), now, true)
        .await
        .0;
    tokio::join!(drain(&db, &clock), drain(&db, &clock));
    assert_eq!(pair(&db, ids[0], ids[1]).await.unwrap(), ["signal_dbm"]);
    assert!(pair(&db, ids[0], ids[2]).await.is_none());
    assert_eq!(
        pair(&db, slow, fast).await.unwrap(),
        ["download_kbps", "upload_kbps", "latency_ms"]
    );
    assert!(pair(&db, slow, suspect).await.is_none());
    assert!(pair(&db, ids[0], fast).await.is_none());
    first.cleanup(&db).await;
    second.cleanup(&db).await;
    third.cleanup(&db).await;
    sqlx::query("DELETE FROM probe_health WHERE sampled_at=$1")
        .bind(at - Duration::seconds(13))
        .execute(&db)
        .await
        .unwrap();
}

#[tokio::test]
async fn concurrent_workers_freeze_each_private_fact_and_publish_once() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    let first = Phone::new(&db).await;
    let second = Phone::new(&db).await;
    let third = Phone::new(&db).await;
    let at = "2026-10-04T16:05:00Z".parse::<DateTime<Utc>>().unwrap();
    let clock = TestClock(at + Duration::minutes(1));
    let week = manila_week(at);
    assert_eq!(week.to_string(), "2026-10-05");
    let mut slow = first.measured(at, 599, 250);
    signal(&mut slow, -90);
    let digest = keccak256(&slow).unwrap();
    let area = parent_area(slow["cell"].as_str().unwrap().parse().unwrap())
        .unwrap()
        .to_string();
    let (left, left_event) = first.accepted(&db, slow, clock.now(), true).await;
    drain(&db, &clock).await;
    assert!(verified_fact(&db, left).await.unwrap().is_none());

    let mut fast = second.measured(at, 4096, 250);
    signal(&mut fast, -106);
    let (right, right_event) = second.accepted(&db, fast, clock.now(), true).await;
    let mut unmatched = third.outage(at);
    unmatched["context"] = json!("outdoor");
    let pending = third.accepted(&db, unmatched, clock.now(), true).await.0;
    tokio::join!(drain(&db, &clock), drain(&db, &clock));

    let result = verified_for_area_week(&db, &area, week).await.unwrap();
    assert_eq!(result.len(), 2);
    assert!(result.iter().all(|row| row.service_available == Some(true)
        && row.field_mask == 15
        && row.signal_type.is_none()
        && row.signal_dbm.is_none()));
    assert!(
        verified_for_area_week(&db, &area, week - Duration::weeks(1))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        verified_for_area_week(&db, "outside-area", week)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(verified_fact(&db, pending).await.unwrap().is_none());
    let slow = verified_fact(&db, left).await.unwrap().unwrap();
    let fast = verified_fact(&db, right).await.unwrap().unwrap();
    assert_eq!(slow.account_id, first.account);
    assert_eq!(slow.digest, digest);
    assert_eq!(slow.captured_at, at);
    assert_eq!(slow.decided_at, clock.now());
    assert_eq!(slow.download_kbps, Some(599));
    assert_eq!(fast.download_kbps, Some(4096));
    assert_ne!(slow.evidence_handle, left);
    assert_ne!(slow.evidence_handle, fast.evidence_handle);

    let mut corroborating_signal = third.measured(at, 3999, 250);
    signal(&mut corroborating_signal, -88);
    let newest = third
        .accepted(&db, corroborating_signal, clock.now(), true)
        .await
        .0;
    sqlx::query(
        "UPDATE outbox_deliveries SET completed_at=NULL,available_at=now() WHERE event_id=ANY($1)",
    )
    .bind([left_event, right_event])
    .execute(&db)
    .await
    .unwrap();
    tokio::join!(drain(&db, &clock), drain(&db, &clock));
    assert_eq!(
        verified_fact(&db, newest)
            .await
            .unwrap()
            .unwrap()
            .field_mask,
        31
    );
    let original = verified_fact(&db, left).await.unwrap().unwrap();
    assert_eq!(original.evidence_handle, slow.evidence_handle);
    assert_eq!(original.field_mask, 15);
    assert!(original.signal_dbm.is_none());
    for id in [left, right, newest] {
        let events: Vec<Value> = sqlx::query_scalar(
            "SELECT payload FROM outbox_events WHERE topic='ReadingVerified' AND business_key=$1",
        )
        .bind(id.to_string())
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(events, [json!({"version":1,"reading_id":id})]);
        let revisions: Vec<(i64, String)> = sqlx::query_as(
            "SELECT revision,state FROM decision_history WHERE reading_id=$1 ORDER BY revision",
        )
        .bind(id)
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(revisions, [(1, "pending".into()), (2, "verified".into())]);
    }

    first.cleanup(&db).await;
    assert!(verified_fact(&db, left).await.unwrap().is_none());
    second.cleanup(&db).await;
    third.cleanup(&db).await;
    sqlx::query("DELETE FROM probe_health WHERE sampled_at=$1")
        .bind(at - Duration::seconds(13))
        .execute(&db)
        .await
        .unwrap();
}
