use sagapps::{
    modules::{bounties, measurements::probes, proofs, rewards, verification},
    platform::{
        chain::{Deployment, LocalChain},
        idempotency, outbox,
        policy::SystemClock,
    },
};
use sqlx::{PgPool, postgres::PgConnectOptions};
use std::{env, error::Error, net::SocketAddr, time::Duration};
use tokio::net::TcpListener;

fn local_registry(chain: Option<&str>, address: Option<&str>) -> Option<[u8; 20]> {
    let mut bytes = [0; 20];
    hex::decode_to_slice(address?.strip_prefix("0x")?, &mut bytes).ok()?;
    (chain == Some("31337") && bytes != [0; 20]).then_some(bytes)
}

fn anchor_chain() -> Option<LocalChain> {
    let path = env::var("SAGAPPS_REGISTRY_MANIFEST").ok()?;
    let deployment: Deployment = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let registry = local_registry(
        env::var("CHAIN_ID").ok().as_deref(),
        env::var("SAGAPPS_REGISTRY_ADDRESS").ok().as_deref(),
    )?;
    if deployment.registry.as_slice() != registry {
        return None;
    }
    LocalChain::new(&env::var("RPC_URL").ok()?, deployment).ok()
}

async fn run_anchors(db: PgPool) {
    let Some(chain) = anchor_chain() else {
        eprintln!("anchoring disabled until local registry manifest and RPC are configured");
        return;
    };
    loop {
        match proofs::anchor_next(&db, &chain).await {
            Ok(true) => continue,
            Ok(false) => (),
            Err(_) => eprintln!("proof anchor queue unavailable"),
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

async fn maintain_proofs(db: PgPool) {
    let registry = local_registry(
        env::var("CHAIN_ID").ok().as_deref(),
        env::var("SAGAPPS_REGISTRY_ADDRESS").ok().as_deref(),
    );
    if registry.is_none() {
        eprintln!("daily proof freezing disabled until local registry configuration is valid");
    }
    let mut tick = tokio::time::interval(Duration::from_secs(60));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut frozen_day = None;
    loop {
        tick.tick().await;
        let now = chrono::Utc::now();
        match proofs::maintain_receipts(&db, now).await {
            Ok(0) => (),
            Ok(count) => eprintln!("unbatched readings expiring within 24 hours: {count}"),
            Err(_) => eprintln!("private proof cleanup or expiry check failed"),
        }
        if let Some(address) = registry
            && frozen_day != Some(now.date_naive())
        {
            match proofs::freeze_due(&db, now, address).await {
                Ok(_) => frozen_day = Some(now.date_naive()),
                Err(_) => eprintln!("daily proof freeze failed, retrying next minute"),
            }
        }
    }
}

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
        if sagapps::modules::coverage::release::maintain(&db, chrono::Utc::now())
            .await
            .is_err()
        {
            eprintln!("coverage publication unavailable");
        }
        if bounties::maintain_releases(&db, chrono::Utc::now())
            .await
            .is_err()
        {
            eprintln!("bounty reservation release unavailable");
        }
        if async {
            let mut tx = db.begin().await?;
            rewards::expire_due(&mut tx, chrono::Utc::now()).await?;
            tx.commit().await
        }
        .await
        .is_err()
        {
            eprintln!("reward expiry unavailable");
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
         decisions, peer_matches, verified_facts, review_actions, verification_incidents,
         proof_batches, proof_references, batch_members, anchor_attempts,
         reward_inputs, earning_decisions, ledger_entries LIMIT 0",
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
    let anchor_worker = tokio::spawn(run_anchors(db.clone()));
    let proof_worker = tokio::spawn(maintain_proofs(db.clone()));
    let verifier = tokio::spawn(verification::run(db.clone()));
    let bounty_worker = tokio::spawn(bounties::run(db.clone()));
    let rewards_worker = tokio::spawn(rewards::run(db.clone()));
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
    bounty_worker.abort();
    rewards_worker.abort();
    anchor_worker.abort();
    proof_worker.abort();
    db.close().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_configured_local_registry_enables_freezing() {
        let address = format!("0x{}", "ab".repeat(20));
        assert_eq!(local_registry(None, None), None);
        assert_eq!(
            local_registry(Some("31337"), Some(&address)),
            Some([0xab; 20])
        );
        assert_eq!(local_registry(Some("3338"), Some(&address)), None);
        assert_eq!(local_registry(None, Some(&address)), None);
        assert_eq!(local_registry(Some("31337"), Some("0x1234")), None);
        assert_eq!(
            local_registry(Some("31337"), Some(&format!("0x{}", "00".repeat(20)))),
            None
        );
    }
}
