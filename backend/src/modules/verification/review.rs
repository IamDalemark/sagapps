use super::{matching, verified_fact};
use crate::{
    modules::{
        identity::{
            roles,
            sessions::{Principal, principal},
        },
        measurements::evidence,
    },
    platform::{
        http::{Input, Page},
        idempotency::{self, Error, Kind, Outcome, Request},
    },
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgExecutor, PgPool, Postgres, Transaction};
use uuid::Uuid;

const CORRECTION: &str = "An error was reported in verified evidence. Publication and settlement for this area and week are paused pending review.";

pub(super) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/admin/reviews", get(queue))
        .route("/admin/reviews/{id}/decision", post(decide))
}

#[derive(Serialize, sqlx::FromRow)]
struct Flag {
    reading_id: Uuid,
    revision: i64,
    reason: String,
    deadline: DateTime<Utc>,
    carrier: String,
    outcome: String,
}

async fn queue(
    State(db): State<PgPool>,
    headers: HeaderMap,
    page: Page,
) -> Result<([(axum::http::HeaderName, &'static str); 1], Json<Value>), StatusCode> {
    let actor = principal(&db, &headers).await?.account_id;
    roles::require(&db, actor, "operator").await?;
    let cursor: Option<Uuid> = page
        .cursor
        .as_deref()
        .map(str::parse)
        .transpose()
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut items: Vec<Flag> = sqlx::query_as(
        "SELECT d.reading_id,d.revision,d.reason,d.deadline,r.carrier,r.outcome
         FROM decisions d JOIN readings r ON r.id=d.reading_id
         WHERE d.state='flagged' AND d.deadline>now() AND r.account_id<>$1
           AND ($2::uuid IS NULL OR d.reading_id>$2)
         ORDER BY d.reading_id LIMIT $3",
    )
    .bind(actor)
    .bind(cursor)
    .bind(i64::from(page.limit) + 1)
    .fetch_all(&db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut next = None;
    if items.len() > usize::from(page.limit) {
        items.pop();
        next = items.last().map(|item| item.reading_id);
    }
    Ok((
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(json!({"items":items,"next_cursor":next})),
    ))
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Disposition {
    Clear,
    Reject,
    Incident,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Action {
    expected_revision: i64,
    reason: String,
    disposition: Disposition,
}

async fn decide(
    State(db): State<PgPool>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Input(mut action): Input<Action>,
) -> Result<Json<Value>, StatusCode> {
    let principal = principal(&db, &headers).await?;
    let actor = principal.account_id;
    action.reason = action.reason.trim().to_owned();
    if action.expected_revision < 1
        || !(1..=500).contains(&action.reason.chars().count())
        || action.reason.chars().any(char::is_control)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .ok_or(StatusCode::BAD_REQUEST)?;
    let operation = format!("POST /admin/reviews/{id}/decision");
    let body = serde_json::to_vec(&action).map_err(|_| StatusCode::BAD_REQUEST)?;
    let outcome = idempotency::execute(
        &db,
        Request {
            caller: actor,
            key,
            operation: &operation,
            body: &body,
            kind: Kind::Json,
        },
        move |tx| Box::pin(async move { authorized(tx, &principal, id).await }),
        move |tx| Box::pin(async move { apply(tx, actor, id, action).await }),
    )
    .await
    .map_err(StatusCode::from)?;
    outcome.response.map(Json).ok_or(StatusCode::CONFLICT)
}

async fn authorized(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    id: Uuid,
) -> Result<bool, Error> {
    Ok(sqlx::query(
        "SELECT 1 FROM role_grants g JOIN sessions s USING(account_id)
         WHERE g.account_id=$1 AND g.role='operator' AND s.id=$2
           AND s.used_at IS NULL AND s.revoked_at IS NULL AND s.access_expires_at>now()
           AND EXISTS (SELECT FROM readings WHERE id=$3 AND account_id<>$1)
         FOR SHARE OF g,s",
    )
    .bind(principal.account_id)
    .bind(principal.session_id)
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?
    .is_some())
}

async fn apply(
    tx: &mut Transaction<'_, Postgres>,
    actor: Uuid,
    id: Uuid,
    action: Action,
) -> Result<Outcome, Error> {
    let reading = evidence(&mut **tx, id).await?.ok_or(Error::Forbidden)?;
    matching::lock(tx, &reading).await?;
    let now = Utc::now();
    let (state, revision, deadline): (String, i64, DateTime<Utc>) = sqlx::query_as(
        "SELECT state,revision,deadline FROM decisions WHERE reading_id=$1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(Error::Conflict)?;
    if action.expected_revision != revision {
        return Err(Error::Conflict);
    }
    let record = Uuid::new_v4();
    if matches!(action.disposition, Disposition::Incident) {
        if state != "verified" {
            return Err(Error::Conflict);
        }
        let fact = verified_fact(&mut **tx, id).await?.ok_or(Error::Conflict)?;
        let inserted = sqlx::query(
            "INSERT INTO verification_incidents(id,evidence_handle,reviewer_id,area,week,reason,opened_at)
             VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(evidence_handle) DO NOTHING",
        )
        .bind(record).bind(fact.evidence_handle).bind(actor).bind(&fact.area)
        .bind(fact.week).bind(action.reason).bind(now).execute(&mut **tx).await?;
        if inserted.rows_affected() == 0 {
            return Err(Error::Conflict);
        }
        return Ok(Outcome {
            resource_id: record,
            response: Some(json!({
                "incident_id":record,"area":fact.area,"week":fact.week,"notice":CORRECTION,
            })),
        });
    }
    if state != "flagged" || deadline <= now {
        return Err(Error::Conflict);
    }
    let (disposition, state, reason) = match action.disposition {
        Disposition::Clear => ("clear", "pending", "reviewer_cleared"),
        Disposition::Reject => ("reject", "rejected", "reviewer_rejected"),
        Disposition::Incident => unreachable!(),
    };
    sqlx::query(
        "INSERT INTO review_actions(id,reading_id,reviewer_id,previous_revision,disposition,reason,acted_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(record).bind(id).bind(actor).bind(revision).bind(disposition).bind(action.reason).bind(now)
    .execute(&mut **tx).await?;
    sqlx::query(
        "WITH changed AS (
            UPDATE decisions SET state=$2,reason=$3,revision=revision+1,decided_at=$4
            WHERE reading_id=$1 RETURNING reading_id,revision,state,reason,decided_at
         )
         INSERT INTO decision_history(reading_id,revision,state,reason,decided_at)
         SELECT reading_id,revision,state,reason,decided_at FROM changed",
    )
    .bind(id)
    .bind(state)
    .bind(reason)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    if state == "pending" {
        matching::record(tx, &reading, now).await?;
    }
    let (state, revision): (String, i64) =
        sqlx::query_as("SELECT state,revision FROM decisions WHERE reading_id=$1")
            .bind(id)
            .fetch_one(&mut **tx)
            .await?;
    Ok(Outcome {
        resource_id: record,
        response: Some(json!({
            "review_id":record,"reading_id":id,"state":state,"revision":revision,
        })),
    })
}

pub async fn area_week_on_hold<'e>(
    db: impl PgExecutor<'e>,
    area: &str,
    week: NaiveDate,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM verification_incidents WHERE area=$1 AND week=$2)",
    )
    .bind(area)
    .bind(week)
    .fetch_one(db)
    .await
}
