use super::{
    OfferError, PublishOffer, close, format_sgp,
    offers::{self, DEFAULT_BONUS_MICRO_SGP},
};
use crate::{
    modules::identity::sessions::principal,
    platform::{
        http::Input,
        idempotency::{self, Error as IdemError, Kind, Outcome, Request},
        policy::{Clock, SystemClock, parent_area},
    },
};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, NaiveDate, Utc};
use h3o::{CellIndex, Resolution};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use std::sync::Arc;
use uuid::Uuid;

type Time = Arc<dyn Clock>;

const PUBLIC_TERMS: &str = "Roster frozen at opening (up to 100 enrolled accounts). One 2 SGP bonus per roster member; normal travel only; later joiners earn base rewards and qualify for future offers.";

pub fn routes() -> Router<PgPool> {
    routes_with_clock(Arc::new(SystemClock))
}

pub fn routes_with_clock(clock: Time) -> Router<PgPool> {
    Router::new()
        .route("/bounties", get(list_public))
        .route("/me/bounties/{id}", get(personal_eligibility))
        .route("/admin/bounties", post(publish_offer))
        .route("/admin/bounties/{id}/close", post(close_offer))
        .route("/admin/bounties/exclusions", post(exclude_cell))
        .route("/admin/bounties/budget", post(fund_budget))
        .layer(Extension(clock))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublicQuery {
    area: Option<String>,
    carrier: Option<String>,
}

#[derive(sqlx::FromRow)]
struct PublicOfferRow {
    id: Uuid,
    cell: String,
    area: String,
    carrier: String,
    policy_version: String,
    bonus_micro_sgp: i64,
    eligible_modalities: Vec<String>,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
}

async fn list_public(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    Query(query): Query<PublicQuery>,
) -> Result<([(header::HeaderName, &'static str); 1], Json<Value>), StatusCode> {
    if let Some(area) = &query.area {
        let cell: CellIndex = area.parse().map_err(|_| StatusCode::BAD_REQUEST)?;
        if cell.resolution() != Resolution::Seven || cell.to_string() != *area {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    if let Some(carrier) = &query.carrier
        && !matches!(carrier.as_str(), "Globe" | "Smart" | "DITO")
    {
        return Err(StatusCode::BAD_REQUEST);
    }

    let now = clock.now();
    let rows: Vec<PublicOfferRow> = sqlx::query_as(
        "SELECT id, cell, area, carrier, policy_version, bonus_micro_sgp,
                eligible_modalities, starts_at, ends_at
         FROM offers
         WHERE ($1::text IS NULL OR area = $1)
           AND ($2::text IS NULL OR carrier = $2)
           AND starts_at <= $3
           AND $3 < LEAST(ends_at, COALESCE(effective_closed_at, ends_at))
         ORDER BY ends_at ASC, cell ASC, carrier ASC
         LIMIT 100",
    )
    .bind(query.area)
    .bind(query.carrier)
    .bind(now)
    .fetch_all(&db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "id": row.id,
                "cell": row.cell,
                "area": row.area,
                "carrier": row.carrier,
                "policy_version": row.policy_version,
                "bonus_sgp": format_sgp(row.bonus_micro_sgp),
                "base_sgp": format_sgp(1_000_000),
                "eligible_modalities": row.eligible_modalities,
                "starts_at": row.starts_at,
                "ends_at": row.ends_at,
                "terms": PUBLIC_TERMS,
            })
        })
        .collect();

    Ok((
        [(header::CACHE_CONTROL, "public, max-age=30")],
        Json(json!({ "items": items })),
    ))
}

async fn personal_eligibility(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    headers: HeaderMap,
    Path(offer_id): Path<Uuid>,
) -> Result<([(header::HeaderName, &'static str); 1], Json<Value>), StatusCode> {
    let caller = principal(&db, &headers).await?.account_id;
    let now = clock.now();

    let offer = sqlx::query_as::<_, (i64, String, DateTime<Utc>, DateTime<Utc>)>(
        "SELECT bonus_micro_sgp, policy_version, starts_at,
                LEAST(ends_at, COALESCE(effective_closed_at, ends_at))
         FROM offers WHERE id=$1",
    )
    .bind(offer_id)
    .fetch_optional(&db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    let (bonus_micro_sgp, policy_version, starts_at, effective_close) = offer;
    let in_roster: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM offer_rosters WHERE offer_id=$1 AND account_id=$2)",
    )
    .bind(offer_id)
    .bind(caller)
    .fetch_one(&db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let matched_reading_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT reading_id FROM offer_matches WHERE offer_id=$1 AND account_id=$2",
    )
    .bind(offer_id)
    .bind(caller)
    .fetch_optional(&db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let active = starts_at <= now && now < effective_close;
    let (eligible_for_bonus, eligibility, reason) = if !in_roster {
        (false, "base_only", "not_in_roster")
    } else if matched_reading_id.is_some() {
        (false, "already_matched", "already_matched_offer")
    } else if !active {
        (false, "closed", "offer_closed")
    } else {
        (true, "bonus_eligible", "roster_member")
    };

    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({
            "offer_id": offer_id,
            "eligible_for_bonus": eligible_for_bonus,
            "eligibility": eligibility,
            "in_roster": in_roster,
            "already_matched": matched_reading_id.is_some(),
            "matched_reading_id": matched_reading_id,
            "bonus_sgp": format_sgp(if eligible_for_bonus { bonus_micro_sgp } else { 0 }),
            "offer_bonus_sgp": format_sgp(bonus_micro_sgp),
            "base_sgp": format_sgp(1_000_000),
            "policy_version": policy_version,
            "reason": reason,
        })),
    ))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PublishInput {
    cell: String,
    carrier: String,
    starts_at: Option<DateTime<Utc>>,
    duration_days: Option<i64>,
    bonus_micro_sgp: Option<i64>,
    funding_ceiling_micro_sgp: Option<i64>,
    eligible_modalities: Option<Vec<String>>,
    baseline_week: Option<NaiveDate>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CloseInput {
    reason: String,
    effective_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ExclusionInput {
    cell: String,
    reason: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BudgetInput {
    amount_micro_sgp: i64,
    reason: String,
}

#[derive(Serialize)]
enum AdminMutation {
    Publish(PublishInput),
    Close(Uuid, CloseInput),
    Exclude(ExclusionInput),
    Fund(BudgetInput),
}

async fn publish_offer(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    headers: HeaderMap,
    Input(body): Input<PublishInput>,
) -> Response {
    mutate(
        &db,
        clock,
        &headers,
        "POST /admin/bounties",
        StatusCode::CREATED,
        AdminMutation::Publish(body),
    )
    .await
}

async fn close_offer(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Input(body): Input<CloseInput>,
) -> Response {
    mutate(
        &db,
        clock,
        &headers,
        &format!("POST /admin/bounties/{id}/close"),
        StatusCode::OK,
        AdminMutation::Close(id, body),
    )
    .await
}

async fn exclude_cell(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    headers: HeaderMap,
    Input(body): Input<ExclusionInput>,
) -> Response {
    mutate(
        &db,
        clock,
        &headers,
        "POST /admin/bounties/exclusions",
        StatusCode::OK,
        AdminMutation::Exclude(body),
    )
    .await
}

async fn fund_budget(
    State(db): State<PgPool>,
    Extension(clock): Extension<Time>,
    headers: HeaderMap,
    Input(body): Input<BudgetInput>,
) -> Response {
    mutate(
        &db,
        clock,
        &headers,
        "POST /admin/bounties/budget",
        StatusCode::OK,
        AdminMutation::Fund(body),
    )
    .await
}

#[derive(Debug)]
enum AdminErr {
    Idem(IdemError),
    Offer(OfferError),
}

impl From<OfferError> for AdminErr {
    fn from(value: OfferError) -> Self {
        Self::Offer(value)
    }
}

impl From<IdemError> for AdminErr {
    fn from(value: IdemError) -> Self {
        Self::Idem(value)
    }
}

impl IntoResponse for AdminErr {
    fn into_response(self) -> Response {
        match self {
            Self::Idem(err) => err.into_response(),
            Self::Offer(err) => {
                let status = match err {
                    OfferError::InvalidInput | OfferError::UnknownCell => StatusCode::BAD_REQUEST,
                    OfferError::NotFound => StatusCode::NOT_FOUND,
                    OfferError::ExcludedCell
                    | OfferError::InvalidBaseline
                    | OfferError::AlreadySampled
                    | OfferError::Overlap
                    | OfferError::Underfunded
                    | OfferError::AlreadyClosed => StatusCode::CONFLICT,
                    OfferError::Database => StatusCode::INTERNAL_SERVER_ERROR,
                };
                status.into_response()
            }
        }
    }
}

async fn authorize_operator(
    tx: &mut Transaction<'_, Postgres>,
    account_id: Uuid,
    session_id: Uuid,
) -> Result<bool, IdemError> {
    Ok(sqlx::query(
        "SELECT 1 FROM role_grants g JOIN sessions s USING(account_id)
         WHERE g.account_id=$1 AND g.role='operator' AND s.id=$2
           AND s.used_at IS NULL AND s.revoked_at IS NULL AND s.access_expires_at>now()
         FOR SHARE OF g, s",
    )
    .bind(account_id)
    .bind(session_id)
    .fetch_optional(&mut **tx)
    .await?
    .is_some())
}

async fn mutate(
    db: &PgPool,
    clock: Time,
    headers: &HeaderMap,
    operation: &str,
    success_status: StatusCode,
    action: AdminMutation,
) -> Response {
    let caller = match principal(db, headers).await {
        Ok(p) => p,
        Err(status) => return status.into_response(),
    };
    let caller_id = caller.account_id;
    let session_id = caller.session_id;
    let Some(key) = headers.get("idempotency-key").and_then(|v| v.to_str().ok()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(body) = serde_json::to_vec(&action) else {
        return StatusCode::BAD_REQUEST.into_response();
    };

    if let AdminMutation::Publish(ref input) = action
        && input
            .cell
            .parse::<CellIndex>()
            .ok()
            .and_then(parent_area)
            .is_none()
    {
        return StatusCode::BAD_REQUEST.into_response();
    }

    let req = Request {
        caller: caller_id,
        key,
        operation,
        body: &body,
        kind: Kind::Json,
    };

    let outcome_err: std::sync::Arc<std::sync::Mutex<Option<OfferError>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let capture_err = outcome_err.clone();

    let result = idempotency::execute(
        db,
        req,
        move |tx| Box::pin(async move { authorize_operator(tx, caller_id, session_id).await }),
        move |tx| {
            Box::pin(async move {
                let now = clock.now();
                let res = match action {
                    AdminMutation::Publish(input) => {
                        let req_offer = PublishOffer {
                            cell: input.cell,
                            carrier: input.carrier,
                            starts_at: input.starts_at.unwrap_or(now),
                            duration_days: input.duration_days,
                            bonus_micro_sgp: input.bonus_micro_sgp,
                            funding_ceiling_micro_sgp: input.funding_ceiling_micro_sgp,
                            eligible_modalities: input.eligible_modalities,
                            baseline_week: input.baseline_week,
                        };
                        offers::publish(tx, caller_id, req_offer, now)
                            .await
                            .map(|offer| Outcome {
                                resource_id: offer.id,
                                response: Some(json!({
                                    "id": offer.id,
                                    "cell": offer.cell,
                                    "area": offer.area,
                                    "carrier": offer.carrier,
                                    "policy_version": offer.policy_version,
                                    "bonus_sgp": format_sgp(offer.bonus_micro_sgp),
                                    "funding_ceiling_sgp": format_sgp(offer.funding_ceiling_micro_sgp),
                                    "eligible_modalities": offer.eligible_modalities,
                                    "starts_at": offer.starts_at,
                                    "ends_at": offer.ends_at,
                                    "baseline_week": offer.baseline_week,
                                })),
                            })
                    }
                    AdminMutation::Close(offer_id, input) => {
                        let effective = input.effective_at.unwrap_or(now);
                        close::safety_close(tx, caller_id, offer_id, &input.reason, effective)
                            .await
                            .map(|closed| Outcome {
                                resource_id: closed.offer_id,
                                response: Some(json!({
                                    "id": closed.offer_id,
                                    "effective_closed_at": closed.effective_closed_at,
                                    "reason": closed.reason,
                                })),
                            })
                    }
                    AdminMutation::Exclude(input) => {
                        offers::exclude_cell(tx, caller_id, &input.cell, &input.reason)
                            .await
                            .map(|()| Outcome {
                                resource_id: Uuid::new_v4(),
                                response: Some(json!({
                                    "cell": input.cell,
                                    "excluded": true,
                                    "reason": input.reason,
                                })),
                            })
                    }
                    AdminMutation::Fund(input) => {
                        offers::fund_budget(tx, caller_id, input.amount_micro_sgp, &input.reason)
                            .await
                            .map(|available| Outcome {
                                resource_id: Uuid::new_v4(),
                                response: Some(json!({
                                    "available_sgp": format_sgp(available),
                                    "default_offer_bonus_sgp": format_sgp(DEFAULT_BONUS_MICRO_SGP),
                                })),
                            })
                    }
                };
                match res {
                    Ok(outcome) => Ok(outcome),
                    Err(err) => {
                        *capture_err.lock().expect("err mutex") = Some(err);
                        Err(IdemError::Conflict)
                    }
                }
            })
        },
    )
    .await;

    if let Some(offer_err) = outcome_err.lock().expect("err mutex").take() {
        return AdminErr::from(offer_err).into_response();
    }

    match result {
        Ok(Outcome { response, .. }) => {
            (success_status, Json(response.unwrap_or_else(|| json!({})))).into_response()
        }
        Err(err) => AdminErr::from(err).into_response(),
    }
}
