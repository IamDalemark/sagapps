use super::telemetry::Access;
use axum::{
    Json, Router,
    extract::{FromRequest, FromRequestParts, Query, Request},
    http::{StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use uuid::Uuid;

pub fn api(routes: Router) -> Router {
    Router::new()
        .nest("/v1", routes)
        .fallback(async || StatusCode::NOT_FOUND)
        .layer(middleware::from_fn(envelope))
}

async fn envelope(req: Request, next: Next) -> Response {
    let id = Uuid::new_v4();
    let access = Access::new(&req, id);
    let mut res = next.run(req).await;
    let status = res.status();
    if status.is_client_error() || status.is_server_error() {
        let (code, message) = match status {
            StatusCode::BAD_REQUEST => ("invalid_request", "Check the request format."),
            StatusCode::UNAUTHORIZED => ("unauthenticated", "Sign in to continue."),
            StatusCode::FORBIDDEN => ("forbidden", "Access denied."),
            StatusCode::NOT_FOUND => ("not_found", "Resource unavailable."),
            StatusCode::METHOD_NOT_ALLOWED => ("method_not_allowed", "Method unavailable."),
            StatusCode::CONFLICT => ("conflict", "Request conflicts with existing state."),
            StatusCode::PAYLOAD_TOO_LARGE => ("too_large", "Reduce the request size."),
            StatusCode::UNPROCESSABLE_ENTITY => ("invalid_fact", "Check the submitted data."),
            StatusCode::TOO_MANY_REQUESTS => ("rate_limited", "Try again later."),
            _ => ("service_error", "Request could not be completed."),
        };
        let mut safe = (
            status,
            Json(json!({"code":code,"message":message,"request_id":id})),
        )
            .into_response();
        if let Some(allow) = res.headers().get(header::ALLOW) {
            safe.headers_mut().insert(header::ALLOW, allow.clone());
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            safe.headers_mut().insert(
                header::RETRY_AFTER,
                res.headers()
                    .get(header::RETRY_AFTER)
                    .cloned()
                    .unwrap_or_else(|| header::HeaderValue::from_static("60")),
            );
        }
        res = safe;
    }
    res.headers_mut().insert(
        "x-request-id",
        id.to_string().parse().expect("UUID is a header value"),
    );
    eprintln!("{}", access.finish(status));
    res
}

/// Request bodies use deny_unknown_fields on the endpoint-specific DTO.
pub struct Input<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Input<T> {
    type Rejection = StatusCode;
    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        Json::<T>::from_request(req, state)
            .await
            .map(|Json(value)| Self(value))
            .map_err(|error| {
                if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
                    error.status()
                } else {
                    StatusCode::BAD_REQUEST
                }
            })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    limit: Option<u16>,
    cursor: Option<String>,
}

pub struct Page {
    pub limit: u16,
    pub cursor: Option<String>,
}

impl<S: Send + Sync> FromRequestParts<S> for Page {
    type Rejection = StatusCode;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Query(params) = Query::<Params>::from_request_parts(parts, state)
            .await
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        let limit = params.limit.unwrap_or(25);
        if !(1..=100).contains(&limit)
            || params.cursor.as_ref().is_some_and(|s| {
                s.is_empty()
                    || s.len() > 512
                    || !s
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            })
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        Ok(Self {
            limit,
            cursor: params.cursor,
        })
    }
}

impl From<super::idempotency::Error> for StatusCode {
    fn from(value: super::idempotency::Error) -> Self {
        use super::idempotency::Error as E;
        match value {
            E::InvalidKey => StatusCode::BAD_REQUEST,
            E::Forbidden => StatusCode::FORBIDDEN,
            E::Conflict => StatusCode::CONFLICT,
            E::Database(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}
impl IntoResponse for super::idempotency::Error {
    fn into_response(self) -> Response {
        StatusCode::from(self).into_response()
    }
}
