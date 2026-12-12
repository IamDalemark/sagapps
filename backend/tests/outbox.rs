mod support;

use sagapps::platform::outbox::*;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

async fn fixture(db: &PgPool, topic: &str, commit: bool) -> Uuid {
    let mut tx = db.begin().await.unwrap();
    let id = publish(&mut tx, topic, "order", &json!({"version":1}))
        .await
        .unwrap();
    sqlx::query("INSERT INTO operator_audit (id,action,reason) VALUES ($1,'publish','fixture')")
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
    if commit {
        tx.commit().await.unwrap();
    } else {
        tx.rollback().await.unwrap();
    }
    id
}

async fn exists(db: &PgPool, id: Uuid) -> bool {
    sqlx::query_scalar("SELECT EXISTS(SELECT FROM operator_audit WHERE id=$1)")
        .bind(id)
        .fetch_one(db)
        .await
        .unwrap()
}

#[tokio::test]
async fn publication_is_atomic_and_unique_per_business_key() {
    let db = support::database().await;
    let topic = Uuid::new_v4().to_string();
    let rolled_back = fixture(&db, &topic, false).await;
    assert!(!exists(&db, rolled_back).await);
    assert!(lease(&db, &topic, "buyer").await.unwrap().is_none());
    let id = fixture(&db, &topic, true).await;
    assert!(exists(&db, id).await);
    let mut tx = db.begin().await.unwrap();
    assert_eq!(
        publish(&mut tx, &topic, "order", &json!({"version":1}))
            .await
            .unwrap(),
        id
    );
    assert!(
        publish(&mut tx, &topic, "order", &json!({"version":2}))
            .await
            .is_err()
    );
    tx.rollback().await.unwrap();
    let event = lease(&db, &topic, "buyer").await.unwrap().unwrap();
    assert_eq!(event.event_id, id);
    assert_eq!(event.payload, json!({"version":1}));
}

#[tokio::test]
async fn restart_fences_stale_workers_and_checkpoints_each_consumer_atomically() {
    let db = support::database().await;
    let topic = Uuid::new_v4().to_string();
    let id = fixture(&db, &topic, true).await;
    let (first, second) = tokio::join!(lease(&db, &topic, "buyer"), lease(&db, &topic, "buyer"));
    let (first, second) = (first.unwrap(), second.unwrap());
    assert!(first.is_some() ^ second.is_some());
    let stale = first.or(second).unwrap();
    sqlx::query("UPDATE outbox_deliveries SET available_at=now() WHERE event_id=$1")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    db.close().await;
    let db = support::database().await;
    let current = lease(&db, &topic, "buyer").await.unwrap().unwrap();
    assert!(!fail(&db, &stale).await.unwrap());
    assert!(begin_effect(&db, &stale).await.unwrap().is_none());
    let effect = Uuid::new_v4();
    for commit in [false, true] {
        let mut tx = begin_effect(&db, &current).await.unwrap().unwrap();
        sqlx::query(
            "INSERT INTO operator_audit (id,action,reason) VALUES ($1,'consume','fixture')",
        )
        .bind(effect)
        .execute(&mut *tx)
        .await
        .unwrap();
        if commit {
            tx.commit().await.unwrap();
        } else {
            tx.rollback().await.unwrap();
        }
        assert_eq!(exists(&db, effect).await, commit);
    }
    assert!(begin_effect(&db, &current).await.unwrap().is_none());
    assert!(lease(&db, &topic, "buyer").await.unwrap().is_none());
    assert_eq!(
        lease(&db, &topic, "rewards")
            .await
            .unwrap()
            .unwrap()
            .event_id,
        id
    );
}

#[tokio::test]
async fn five_failures_back_off_then_require_audited_replay() {
    let db = support::database().await;
    let topic = Uuid::new_v4().to_string();
    let id = fixture(&db, &topic, true).await;
    let actor = Uuid::new_v4();
    for attempt in 1..=5 {
        let event = lease(&db, &topic, "buyer").await.unwrap().unwrap();
        assert!(fail(&db, &event).await.unwrap());
        assert!(lease(&db, &topic, "buyer").await.unwrap().is_none());
        sqlx::query("UPDATE outbox_deliveries SET available_at=now() WHERE event_id=$1")
            .bind(id)
            .execute(&db)
            .await
            .unwrap();
        if attempt < 5 {
            assert!(!replay(&db, id, "buyer", actor, "premature").await.unwrap());
        }
    }
    assert!(lease(&db, &topic, "buyer").await.unwrap().is_none());
    assert!(alert_count(&db).await.unwrap() > 0);
    assert!(
        replay(&db, id, "buyer", actor, "dependency restored")
            .await
            .unwrap()
    );
    let event = lease(&db, &topic, "buyer").await.unwrap().unwrap();
    assert_eq!(event.event_id, id);
    assert_eq!(event.business_key, "order");
    let audits: i64 = sqlx::query_scalar("SELECT count(*) FROM operator_audit WHERE actor_id=$1")
        .bind(actor)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(audits, 1);
}
