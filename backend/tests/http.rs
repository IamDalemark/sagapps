use axum::{
    Json, Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
    routing::{get, post},
};
use sagapps::platform::{
    http::{Input, Page, api},
    telemetry::Access,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tower::ServiceExt;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expected {
    value: u32,
}

fn example() -> Router {
    api(Router::new()
        .route("/items", get(async |page: Page| Json(json!(page.limit))))
        .route(
            "/items",
            post(async |Input(data): Input<Expected>| Json(json!(data.value))),
        ))
}

#[tokio::test]
async fn rejects_invalid_input_without_echoing_sensitive_values() {
    for (uri, method, body, status) in [
        (
            "/v1/items",
            "POST",
            r#"{"value":3,"location":"secret"}"#,
            400,
        ),
        ("/v1/items", "POST", r#"{"value":"secret"}"#, 400),
        ("/v1/items", "POST", "{", 400),
        ("/v1/items?limit=101", "GET", "", 400),
        ("/v1/items?limit=0", "GET", "", 400),
        ("/v1/items?cursor=secret%20cursor", "GET", "", 400),
        ("/v1/items", "DELETE", "", 405),
        ("/v2/secret", "GET", "", 404),
    ] {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("Content-Type", "application/json")
            .header("x-request-id", "secret")
            .body(Body::from(body))
            .unwrap();
        let res = example().oneshot(req).await.unwrap();
        assert_eq!(res.status().as_u16(), status);
        let id = res.headers()["x-request-id"]
            .to_str()
            .unwrap()
            .parse::<uuid::Uuid>()
            .unwrap();
        let value: Value =
            serde_json::from_slice(&to_bytes(res.into_body(), 1024).await.unwrap()).unwrap();
        assert_eq!(value["request_id"], id.to_string());
        assert!(value["code"].is_string() && value["message"].is_string());
        assert!(!value.to_string().contains("secret"));
    }
}

#[tokio::test]
async fn default_and_upper_bound_are_valid() {
    for (uri, limit) in [
        ("/v1/items", "25"),
        ("/v1/items?limit=100&cursor=a_b-12", "100"),
    ] {
        let res = example()
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(res.headers().contains_key("x-request-id"));
        assert_eq!(to_bytes(res.into_body(), 16).await.unwrap(), limit);
    }
}

#[test]
fn access_record_never_contains_request_data() {
    let req = Request::post("/wallet/secret?lat=10.81")
        .header("authorization", "Bearer secret")
        .header("x-forwarded-for", "127.0.0.1")
        .body("private receipt")
        .unwrap();
    let id = uuid::Uuid::new_v4();
    let line = Access::new(&req, id).finish(StatusCode::BAD_REQUEST);
    assert_eq!(line, format!("request_id={id} method=POST status=400"));
}

#[tokio::test]
async fn changed_request_key_payload_maps_to_a_safe_conflict() {
    use sagapps::platform::idempotency::Error;
    let routes = api(Router::new().route("/retry", post(async || Error::Conflict)));
    let res = routes
        .oneshot(Request::post("/v1/retry").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let data: Value =
        serde_json::from_slice(&to_bytes(res.into_body(), 1024).await.unwrap()).unwrap();
    assert_eq!(data["code"], "conflict");
}
