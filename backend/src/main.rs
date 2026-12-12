use std::{env, error::Error};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    if !env::args().skip(1).eq(["serve"]) {
        return Err("usage: sagapps serve".into());
    }
    let addr = env::var("SAGAPPS_BIND").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = TcpListener::bind(addr).await?;
    eprintln!("Sagapps listening on {}", listener.local_addr()?);
    axum::serve(listener, sagapps::router())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
