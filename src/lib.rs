//! HTTP compatibility layer for the original ICP lookup service.
mod captcha;
mod config;
mod icp;
mod input;
mod ratelimit;
mod slider;

use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{ConnectInfo, DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, Uri, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};

use captcha::Captcha;
pub use config::{ApiFormat, Config};
use icp::Upstream;
use input::{Batch, InternalQuery, Options, Query};
use ratelimit::RateLimit;

struct App {
    captcha: Captcha,
    limiter: RateLimit,
    upstream: Upstream,
    /// Shared secret for `/internal/query`. None keeps the endpoint closed.
    internal_key: Option<String>,
}

/// Compare without leaking which byte differed to a caller timing the response.
fn secret_matches(expected: &str, provided: &str) -> bool {
    expected.len() == provided.len()
        && expected
            .bytes()
            .zip(provided.bytes())
            .fold(0, |differences, (a, b)| differences | (a ^ b))
            == 0
}

/// Build within the Tokio runtime that will serve the app.
pub fn router(mut config: Config) -> Router {
    let app = Arc::new(App {
        captcha: Captcha::new(config.captcha_secret.take(), config.captcha_ttl),
        limiter: RateLimit::new(config.rate_limit, config.rate_window),
        internal_key: config.internal_key.take(),
        upstream: Upstream::new(config),
    });
    let weak = Arc::downgrade(&app);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let Some(app) = weak.upgrade() else { break };
            app.limiter.prune();
        }
    });

    Router::new()
        .route(
            "/",
            get(async || Html(include_str!("../index.html"))).head(method_error),
        )
        .route("/api/captcha", get(captcha).head(method_error))
        .route("/api/query", post(query))
        .route("/api/batch", post(batch))
        // Trusted server-to-server entry point for the beian-site backend.
        .route("/internal/query", get(internal_query).head(method_error))
        // FastAPI's generated documentation is served verbatim without a Python runtime.
        .route(
            "/openapi.json",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "application/json")],
                    include_str!("http/openapi.json"),
                )
            }),
        )
        .route("/docs", get(async || Html(include_str!("http/docs.html"))))
        .route(
            "/docs/oauth2-redirect",
            get(async || Html(include_str!("http/oauth2-redirect.html"))),
        )
        .route(
            "/redoc",
            get(async || Html(include_str!("http/redoc.html"))),
        )
        .method_not_allowed_fallback(method_error)
        .fallback(not_found)
        .layer(DefaultBodyLimit::disable())
        .with_state(app)
}

async fn method_error(uri: Uri) -> impl IntoResponse {
    let allow = match uri.path() {
        "/" | "/api/captcha" => "GET",
        "/api/query" | "/api/batch" => "POST",
        "/internal/query" => "GET",
        _ => "GET, HEAD",
    };
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(header::ALLOW, allow)],
        Json(json!({"detail":"Method Not Allowed"})),
    )
}

async fn not_found(uri: Uri, headers: HeaderMap) -> Response {
    let trimmed = uri.path().trim_end_matches('/');
    if trimmed != uri.path()
        && matches!(
            trimmed,
            "/api/captcha"
                | "/api/query"
                | "/api/batch"
                | "/internal/query"
                | "/docs"
                | "/docs/oauth2-redirect"
                | "/redoc"
                | "/openapi.json"
        )
    {
        let mut location = String::new();
        if let Some(host) = headers
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.parse::<axum::http::uri::Authority>().ok())
        {
            location = format!("http://{host}");
        }
        location.push_str(trimmed);
        if let Some(query) = uri.query() {
            location.push('?');
            location.push_str(query);
        }
        return (
            StatusCode::TEMPORARY_REDIRECT,
            [(header::LOCATION, location)],
        )
            .into_response();
    }
    (StatusCode::NOT_FOUND, Json(json!({"detail":"Not Found"}))).into_response()
}

async fn captcha(State(app): State<Arc<App>>) -> Json<Value> {
    let (token, image) = app.captcha.issue();
    Json(json!({"token": token, "image": image}))
}

async fn query(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Query,
) -> Response {
    let search = req.search.trim();
    if let Err(err) = app.validate(peer.ip(), &req.options, search.is_empty()) {
        return err.into_response();
    }
    Json(app.lookup(search, req.options.service_type).await).into_response()
}

async fn batch(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Batch,
) -> Response {
    let terms: Vec<_> = req
        .searches
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if let Err(err) = app.validate(peer.ip(), &req.options, terms.is_empty()) {
        return err.into_response();
    }
    let mut results = Vec::with_capacity(terms.len());
    for search in terms {
        let mut item = app.lookup(search, req.options.service_type).await;
        item["search"] = Value::String(search.to_owned());
        results.push(item);
    }
    Json(BatchResponse { results }).into_response()
}

/// Shared-secret endpoint for our own backend, which applies its own per-IP
/// limit and captcha upstream. No graphic captcha and no per-IP window here,
/// matching the original: the caller is a trusted service, not a browser.
async fn internal_query(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    req: InternalQuery,
) -> Response {
    let provided = headers
        .get("x-internal-key")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !app
        .internal_key
        .as_deref()
        .is_some_and(|key| secret_matches(key, provided))
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"invalid or missing x-internal-key"})),
        )
            .into_response();
    }
    let search = req.search.trim();
    if search.is_empty() {
        return Json(json!({"error":"请输入查询内容"})).into_response();
    }
    Json(app.lookup(search, req.service_type).await).into_response()
}

#[derive(serde::Serialize)]
struct BatchResponse {
    results: Vec<Value>,
}

impl App {
    fn validate(
        &self,
        ip: IpAddr,
        options: &Options,
        empty: bool,
    ) -> Result<(), (StatusCode, Json<Value>)> {
        let (status, message) = if !self.limiter.allow(ip) {
            (StatusCode::TOO_MANY_REQUESTS, "请求过于频繁，请稍后再试")
        } else if empty {
            (StatusCode::OK, "请输入查询内容")
        } else if !self
            .captcha
            .verify(&options.captcha_token, &options.captcha_answer)
        {
            (StatusCode::OK, "验证码错误，请重试")
        } else {
            return Ok(());
        };
        Err((status, Json(json!({"error":message}))))
    }

    async fn lookup(&self, search: &str, service_type: i64) -> Value {
        match self.upstream.query(search, service_type).await {
            Ok(rows) => json!({"rows":rows}),
            Err(message) => json!({"error":message}),
        }
    }
}
