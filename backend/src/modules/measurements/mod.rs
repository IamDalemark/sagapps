pub(crate) mod cohort;
mod envelope;
mod history;
mod ingest;
pub mod probes;

pub(crate) use envelope::Observation;
pub use history::{Evidence, ProbeEvidence, evidence};

use axum::{
    Router,
    extract::DefaultBodyLimit,
    routing::{get, post},
};
use sqlx::{PgPool, Postgres, Transaction};

use super::identity::sessions::Principal;

type Tx = Transaction<'static, Postgres>;

async fn lock_account(tx: &mut Tx, owner: &Principal) -> Result<bool, sqlx::Error> {
    // Use the same account lock as consent changes and account deletion.
    let account =
        sqlx::query_scalar::<_, uuid::Uuid>("SELECT id FROM accounts WHERE id=$1 FOR UPDATE")
            .bind(owner.account_id)
            .fetch_optional(&mut **tx)
            .await?;
    if account.is_none() {
        return Ok(false);
    }
    let session = sqlx::query(
        "SELECT 1 FROM sessions WHERE id=$1 AND account_id=$2
         AND used_at IS NULL AND revoked_at IS NULL AND access_expires_at>clock_timestamp()
         FOR SHARE",
    )
    .bind(owner.session_id)
    .bind(owner.account_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(session.is_some())
}

pub fn routes() -> Router<PgPool> {
    probes::routes()
        .route(
            "/readings",
            post(ingest::accept).layer(DefaultBodyLimit::max(64 * 1024)),
        )
        .route("/me/readings", get(history::list))
}
