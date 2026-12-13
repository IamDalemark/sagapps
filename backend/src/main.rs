use sagapps::{
    modules::{measurements::probes, verification},
    platform::{idempotency, outbox, policy::SystemClock},
};
use sqlx::{PgPool, postgres::PgConnectOptions};
use std::{env, error::Error, net::SocketAddr, time::Duration};
use tokio::net::TcpListener;

async fn maintain(db: PgPool) {
    let mut interval = tokio::time::interval(Duration::from_secs(60));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        if probes::sample_health(&db).await.is_err() {
            eprintln!("probe health unavailable");
        }
        if idempotency::purge_expired(&db).await.is_err() {
            eprintln!("request cache cleanup failed");
        }
        if verification::expire_due(&db, &SystemClock).await.is_err() {
            eprintln!("verification expiry unavailable");
        }
        match outbox::alert_count(&db).await {
            Ok(0) => (),
            Ok(count) => eprintln!("outbox deliveries awaiting review: {count}"),
            Err(_) => eprintln!("outbox status unavailable"),
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let command = args.next().unwrap_or_default();
    if args.next().is_some() || !matches!(command.as_str(), "migrate" | "serve") {
        return Err("usage: sagapps migrate | serve".into());
    }
    let mode = env::var("SAGAPPS_MODE").unwrap_or_else(|_| "local".into());
    if !matches!(mode.as_str(), "local" | "synthetic") {
        return Err("field operation is disabled in this development build".into());
    }
    let opts = env::var("DATABASE_URL")?
        .parse::<PgConnectOptions>()
        .map_err(|_| "invalid DATABASE_URL")?;
    let allowed = if mode == "synthetic" {
        "sagapps_synthetic"
    } else {
        "sagapps"
    };
    if opts.get_database() != Some(allowed)
        || !matches!(opts.get_host(), "localhost" | "127.0.0.1" | "::1")
    {
        return Err("use the dedicated loopback database for this mode".into());
    }
    let db = PgPool::connect_with(opts)
        .await
        .map_err(|_| "database connection failed")?;
    if command == "migrate" {
        sqlx::migrate!().run(&db).await?;
        return Ok(());
    }
    let addr: SocketAddr = env::var("SAGAPPS_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8080".into())
        .parse()?;
    if !addr.ip().is_loopback() {
        return Err("serve on loopback behind local HTTPS only".into());
    }
    sqlx::query(
        "SELECT 1 FROM mutation_requests, outbox_deliveries, probe_health,
         decisions, peer_matches, verified_facts, review_actions, verification_incidents LIMIT 0",
    )
    .execute(&db)
    .await
    .map_err(|_| "run sagapps migrate first")?;
    if let Ok(raw) = env::var("SAGAPPS_OPERATOR_ID") {
        sagapps::modules::identity::roles::seed(&db, raw.parse()?).await?;
    }
    let listener = TcpListener::bind(addr).await?;
    eprintln!("Sagapps listening on {}", listener.local_addr()?);
    let worker = tokio::spawn(maintain(db.clone()));
    let verifier = tokio::spawn(verification::run(db.clone()));
    axum::serve(
        listener,
        sagapps::application(db.clone()).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    worker.abort();
    verifier.abort();
    db.close().await;
    Ok(())
}
