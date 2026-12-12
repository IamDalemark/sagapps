use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::env;

// Validate the parsed options before establishing any connection, even for migrations.
pub fn test_options(app: &str, test: &str) -> Result<PgConnectOptions, &'static str> {
    let app = app
        .parse::<PgConnectOptions>()
        .map_err(|_| "Invalid application URL")?;
    let test = test
        .parse::<PgConnectOptions>()
        .map_err(|_| "Invalid test URL")?;
    if !matches!(test.get_host(), "localhost" | "127.0.0.1" | "::1")
        || test.get_socket().is_some()
        || test.get_database() != Some("sagapps_test")
        || app.get_database().unwrap_or(app.get_username()) == "sagapps_test"
    {
        return Err("Use a dedicated loopback sagapps_test database");
    }
    Ok(test)
}

pub async fn database() -> PgPool {
    let app = env::var("DATABASE_URL").expect("Set DATABASE_URL");
    let test = env::var("TEST_DATABASE_URL").expect("Set TEST_DATABASE_URL");
    let options = test_options(&app, &test).expect("Unsafe test configuration");
    let db = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .unwrap();
    let name: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(name, "sagapps_test");
    sqlx::migrate!().run(&db).await.unwrap();
    db
}
