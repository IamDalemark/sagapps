use axum::http::{Method, Request, StatusCode};
use uuid::Uuid;

/// Keep raw paths, arbitrary method tokens, IPs, headers and payloads out of logs.
pub struct Access {
    id: Uuid,
    method: &'static str,
}

impl Access {
    pub fn new<B>(req: &Request<B>, id: Uuid) -> Self {
        let method = match *req.method() {
            Method::GET => "GET",
            Method::POST => "POST",
            Method::PUT => "PUT",
            Method::PATCH => "PATCH",
            Method::DELETE => "DELETE",
            Method::HEAD => "HEAD",
            Method::OPTIONS => "OPTIONS",
            _ => "OTHER",
        };
        Self { id, method }
    }

    pub fn finish(self, status: StatusCode) -> String {
        format!(
            "request_id={} method={} status={}",
            self.id,
            self.method,
            status.as_u16()
        )
    }
}
