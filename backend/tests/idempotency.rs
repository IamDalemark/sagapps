mod support;

use sagapps::platform::idempotency::{self, Error, Kind, Outcome, Request, execute};
use serde_json::json;
use uuid::Uuid;

fn request(key: &str) -> Request<'_> {
    Request {
        caller: Uuid::new_v4(),
        key,
        operation: "POST /v1/orders",
        body: br#"{"units":1}"#,
        kind: Kind::Json,
    }
}

async fn create(db: &sqlx::PgPool, req: Request<'_>, authorized: bool) -> Result<Outcome, Error> {
    execute(
        db,
        req,
        |_| Box::pin(async move { Ok(authorized) }),
        |tx| {
            Box::pin(async move {
                let id = Uuid::new_v4();
                sqlx::query(
                    "INSERT INTO operator_audit (id,actor_id,action,reason)
                     VALUES ($1,$2,'order','fixture')",
                )
                .bind(id)
                .bind(req.caller)
                .execute(&mut **tx)
                .await?;
                Ok(Outcome {
                    resource_id: id,
                    response: Some(json!({"id": id})),
                })
            })
        },
    )
    .await
}

#[tokio::test]
async fn concurrent_retries_authorize_each_time_and_scope_by_caller_and_digest() {
    let db = support::database().await;
    let req = request("same-key");
    let (left, right) = tokio::join!(create(&db, req, true), create(&db, req, true));
    let original = left.unwrap();
    assert_eq!(right.unwrap(), original);
    assert!(matches!(
        create(&db, req, false).await,
        Err(Error::Forbidden)
    ));
    for changed in [
        Request { body: b"{}", ..req },
        Request {
            operation: "POST /v1/other",
            ..req
        },
    ] {
        assert!(matches!(
            create(&db, changed, true).await,
            Err(Error::Conflict)
        ));
    }
    assert_ne!(create(&db, request(req.key), true).await.unwrap(), original);
    assert!(matches!(
        create(&db, request(" "), true).await,
        Err(Error::InvalidKey)
    ));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM operator_audit WHERE actor_id=$1")
        .bind(req.caller)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn expiry_discards_only_the_response() {
    let db = support::database().await;
    let req = request("expires");
    let original = create(&db, req, true).await.unwrap();
    sqlx::query(
        "UPDATE mutation_requests SET created_at=now()-interval '7 days' WHERE caller_id=$1",
    )
    .bind(req.caller)
    .execute(&db)
    .await
    .unwrap();
    let replay = create(&db, req, true).await.unwrap();
    assert_eq!(replay.resource_id, original.resource_id);
    assert!(replay.response.is_none());
    idempotency::purge_expired(&db).await.unwrap();
    let cleared: bool =
        sqlx::query_scalar("SELECT response IS NULL FROM mutation_requests WHERE caller_id=$1")
            .bind(req.caller)
            .fetch_one(&db)
            .await
            .unwrap();
    assert!(cleared);
    assert_eq!(create(&db, req, true).await.unwrap(), replay);
}

#[tokio::test]
async fn credentials_and_exports_never_enter_the_cache() {
    let db = support::database().await;
    for kind in [Kind::Credentials, Kind::Export] {
        let req = Request {
            kind,
            ..request("private")
        };
        let original = create(&db, req, true).await.unwrap();
        assert!(original.response.is_some());
        let replay = create(&db, req, true).await.unwrap();
        assert_eq!(replay.resource_id, original.resource_id);
        assert!(replay.response.is_none());
        let discarded: bool =
            sqlx::query_scalar("SELECT response IS NULL FROM mutation_requests WHERE caller_id=$1")
                .bind(req.caller)
                .fetch_one(&db)
                .await
                .unwrap();
        assert!(discarded);
    }
}
