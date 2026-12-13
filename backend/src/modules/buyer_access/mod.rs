mod access;
mod catalog;
mod checkout;
mod history;

pub use access::can_read;
pub use checkout::{Revenue, revenue};

use crate::{
    modules::identity::{roles, sessions::principal},
    platform::{
        http::Input,
        idempotency::{self, Error, Kind, Outcome, Request},
        policy::{Clock, SystemClock},
    },
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Serialize;
use serde_json::json;
use sqlx::{PgPool, Postgres, Transaction};
use std::sync::Arc;
use uuid::Uuid;

type Tx = Transaction<'static, Postgres>;
type Time = Arc<dyn Clock>;

pub fn routes() -> Router<PgPool> {
    routes_with_clock(Arc::new(SystemClock))
}

pub fn routes_with_clock(clock: Time) -> Router<PgPool> {
    Router::new()
        .route("/orders", post(quote))
        .route("/orders/{id}/simulate", post(simulate))
        .route("/me/orders", get(history::list))
        .route("/admin/entitlements/{id}/revoke", post(revoke))
        .route("/admin/sales/catalog", post(approve_catalog))
        .layer(Extension(clock))
}

#[derive(Serialize)]
enum Mutation {
    Quote(catalog::Quote),
    Simulate(Uuid, checkout::Simulation),
    Revoke(Uuid, access::Revocation),
    ApproveCatalog(catalog::CatalogApproval),
}

async fn quote(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    headers: HeaderMap,
    Input(body): Input<catalog::Quote>,
) -> Response {
    mutate(&db, clock, &headers, Mutation::Quote(body)).await
}

async fn simulate(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Input(body): Input<checkout::Simulation>,
) -> Response {
    mutate(&db, clock, &headers, Mutation::Simulate(id, body)).await
}

async fn revoke(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Input(body): Input<access::Revocation>,
) -> Response {
    mutate(&db, clock, &headers, Mutation::Revoke(id, body)).await
}

async fn approve_catalog(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    headers: HeaderMap,
    Input(body): Input<catalog::CatalogApproval>,
) -> Response {
    mutate(&db, clock, &headers, Mutation::ApproveCatalog(body)).await
}

async fn authorize(db: &PgPool, headers: &HeaderMap, role: &str) -> Result<Uuid, StatusCode> {
    let account = principal(db, headers).await?.account_id;
    roles::require(db, account, role).await?;
    Ok(account)
}

async fn mutate(db: &PgPool, clock: Time, headers: &HeaderMap, action: Mutation) -> Response {
    let role = if matches!(action, Mutation::Revoke(..) | Mutation::ApproveCatalog(..)) {
        "operator"
    } else {
        "buyer"
    };
    let caller = match authorize(db, headers, role).await {
        Ok(id) => id,
        Err(status) => return status.into_response(),
    };
    let Some(key) = headers.get("idempotency-key").and_then(|v| v.to_str().ok()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(body) = serde_json::to_vec(&action) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let req = Request {
        caller,
        key,
        operation: "buyer-access",
        body: &body,
        kind: Kind::Json,
    };
    let result = idempotency::execute(
        db,
        req,
        move |tx| {
            Box::pin(async move {
                // Serialize competing checkouts for one owner, even for distinct order IDs.
                let found = sqlx::query_scalar::<_, Uuid>(
                    "SELECT account_id FROM role_grants WHERE account_id=$1 AND role=$2 FOR UPDATE",
                )
                .bind(caller)
                .bind(role)
                .fetch_optional(&mut **tx)
                .await?;
                Ok(found.is_some())
            })
        },
        move |tx| {
            Box::pin(async move {
                let now = clock.now();
                match action {
                    Mutation::Quote(body) => catalog::quote(tx, caller, body, now).await,
                    Mutation::Simulate(id, body) => {
                        checkout::simulate(tx, caller, id, body, now).await
                    }
                    Mutation::Revoke(id, body) => access::revoke(tx, caller, id, body, now).await,
                    Mutation::ApproveCatalog(body) => {
                        catalog::approve_release(tx, caller, body, now).await
                    }
                }
            })
        },
    )
    .await;
    match result {
        Ok(Outcome {
            resource_id,
            response,
        }) => Json(response.unwrap_or_else(|| json!({"id":resource_id}))).into_response(),
        Err(err) => err.into_response(),
    }
}
