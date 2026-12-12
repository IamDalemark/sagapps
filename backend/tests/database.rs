mod support;

#[test]
fn refuse_ambiguous_or_shared_databases() {
    let app = "postgres://localhost/sagapps";
    let test = "postgres://127.0.0.1/sagapps_test";
    assert!(support::test_options(app, test).is_ok());
    for (a, b) in [
        (app, app),
        (test, test),
        ("postgres://localhost/sagapps_test", test),
        (app, "postgres://remote/sagapps_test"),
        (app, "postgres://localhost/postgres"),
    ] {
        assert!(support::test_options(a, b).is_err());
    }
}

#[tokio::test]
async fn fresh_schema_rolls_fixture_back() {
    let db = support::database().await;
    let version: i32 = sqlx::query_scalar("SELECT current_setting('server_version_num')::integer")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(version / 10000, 17);
    let id = uuid::Uuid::new_v4();
    let mut tx = db.begin().await.unwrap();
    sqlx::query("INSERT INTO operator_audit (id, action, reason) VALUES ($1,'test','fixture')")
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM operator_audit WHERE id=$1")
        .bind(id)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 0);
}
