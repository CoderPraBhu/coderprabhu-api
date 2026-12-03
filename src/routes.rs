//! HTTP layer: the Rust counterpart of `IndexController`, `VisitorController`, `VisitorService`,
//! the actuator health probes, `@CrossOrigin(origins = "*")` and Spring Security's default headers.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router, middleware};
use chrono::{DateTime, Timelike, Utc};
use chrono_tz::{America::Los_Angeles, Tz};
use mongodb::bson::{self, oid::ObjectId};
use serde::Serialize;
use serde_json::json;
use tower_http::cors::{Any, CorsLayer};

use crate::device::DeviceParser;
use crate::store::{Store, VisitorDoc};

pub struct AppState {
    pub store: Store,
    pub parser: DeviceParser,
}

pub fn router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET]);
    Router::new()
        .route("/", get(|| async { "Home" }))
        .route("/hello", get(|| async { "Moto: Build. Ship. Repeat." }))
        .route("/visit", get(visit))
        .route("/count", get(count))
        .route("/unique", get(unique))
        .route("/actuator/health", get(health))
        .route("/actuator/health/liveness", get(health))
        .route("/actuator/health/readiness", get(health))
        .layer(cors)
        .layer(middleware::map_response(security_headers))
        .with_state(state)
}

/// The response of `/visit`. Field order and names match the JSON the Java app returned.
#[derive(Debug, Serialize)]
pub struct Visit {
    device: String,
    id: String,
    ip: String,
    #[serde(rename = "zonedDateTime")]
    zoned_date_time: String,
}

async fn visit(
    State(state): State<Arc<AppState>>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<Visit>, ApiError> {
    let ip = client_ip(&headers, remote);
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let device = state.parser.describe(user_agent);
    let now = Utc::now().with_timezone(&Los_Angeles);
    tracing::info!("New visit from IP: {ip}, Device: {device} at : {now}");

    let doc = VisitorDoc {
        id: ObjectId::new(),
        ip,
        device,
        zoned_date_time: bson::DateTime::from_millis(now.timestamp_millis()),
    };
    state.store.insert(&doc).await?;
    tracing::info!("Visit recorded {}", doc.id);

    Ok(Json(Visit {
        device: doc.device,
        id: doc.id.to_hex(),
        ip: doc.ip,
        zoned_date_time: java_iso_offset(&now),
    }))
}

async fn count(State(state): State<Arc<AppState>>) -> Result<Json<u64>, ApiError> {
    let total = state.store.count().await?;
    tracing::info!("Total visitors so far: {total}");
    Ok(Json(total))
}

async fn unique(State(state): State<Arc<AppState>>) -> Result<Json<i64>, ApiError> {
    let unique = state.store.unique_ips().await?;
    tracing::info!("Unique visitors so far: {unique}");
    Ok(Json(unique))
}

/// Liveness and readiness. Like the Spring probes, readiness does not ping MongoDB, so a
/// short Atlas blip does not take the only replica out of the Service.
async fn health() -> Json<serde_json::Value> {
    Json(json!({ "status": "UP" }))
}

/// First entry of `X-Forwarded-For` (set by the GKE load balancer), else the socket peer.
/// Clients can send their own `X-Forwarded-For`, which the load balancer appends to, so this
/// IP can be spoofed; fine for visitor stats, and the same as the Java app did.
fn client_ip(headers: &HeaderMap, remote: SocketAddr) -> String {
    match headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        Some(xff) => xff.split(',').next().unwrap_or("").trim().to_owned(),
        None => remote.ip().to_string(),
    }
}

/// ISO-8601 with offset, formatted like Java's `ZonedDateTime` through Jackson:
/// fraction digits only as needed (`.62846751`, none when zero), offset as `-08:00`.
fn java_iso_offset(t: &DateTime<Tz>) -> String {
    let nanos = t.nanosecond() % 1_000_000_000; // chrono encodes leap seconds as nanos >= 1e9
    let fraction = if nanos == 0 {
        String::new()
    } else {
        format!(".{nanos:09}").trim_end_matches('0').to_owned()
    };
    format!(
        "{}{fraction}{}",
        t.format("%Y-%m-%dT%H:%M:%S"),
        t.format("%:z")
    )
}

/// The headers Spring Security added to every response.
async fn security_headers(mut response: Response) -> Response {
    let h = response.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::X_XSS_PROTECTION, HeaderValue::from_static("0"));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-store, max-age=0, must-revalidate"),
    );
    h.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    h.insert(header::EXPIRES, HeaderValue::from_static("0"));
    response
}

/// A MongoDB failure becomes a 500 with a JSON body; details go to the log only.
pub struct ApiError(mongodb::error::Error);

impl From<mongodb::error::Error> for ApiError {
    fn from(e: mongodb::error::Error) -> Self {
        Self(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        tracing::error!("MongoDB error: {}", self.0);
        let body = json!({ "status": 500, "error": "Internal Server Error" });
        (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use chrono::TimeZone;
    use tower::ServiceExt;

    async fn test_router() -> Router {
        // The client connects lazily, so routes that do not touch MongoDB work without a server.
        let store = Store::connect("mongodb://127.0.0.1:1/?serverSelectionTimeoutMS=100")
            .await
            .unwrap();
        let parser = DeviceParser::new().unwrap();
        router(Arc::new(AppState { store, parser }))
    }

    async fn get_text(path: &str) -> (StatusCode, HeaderMap, String) {
        let request = Request::get(path)
            .header(header::ORIGIN, "http://localhost:3000")
            .body(Body::empty())
            .unwrap();
        let response = test_router().await.oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let bytes = to_bytes(body, usize::MAX).await.unwrap();
        (
            parts.status,
            parts.headers,
            String::from_utf8(bytes.to_vec()).unwrap(),
        )
    }

    #[tokio::test]
    async fn index_and_hello() {
        assert_eq!(get_text("/").await.2, "Home");
        let (status, headers, body) = get_text("/hello").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "Moto: Build. Ship. Repeat.");
        assert_eq!(headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        assert_eq!(headers[header::X_FRAME_OPTIONS], "DENY");
    }

    #[tokio::test]
    async fn health_probes_are_up() {
        for path in ["/actuator/health/liveness", "/actuator/health/readiness"] {
            let (status, _, body) = get_text(path).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body, r#"{"status":"UP"}"#);
        }
    }

    #[tokio::test]
    async fn unknown_path_is_404() {
        assert_eq!(get_text("/nope").await.0, StatusCode::NOT_FOUND);
    }

    #[test]
    fn client_ip_prefers_first_forwarded_entry() {
        let remote: SocketAddr = "127.0.0.1:5000".parse().unwrap();
        let mut headers = HeaderMap::new();
        assert_eq!(client_ip(&headers, remote), "127.0.0.1");
        headers.insert("x-forwarded-for", "203.0.113.7 , 10.0.0.1".parse().unwrap());
        assert_eq!(client_ip(&headers, remote), "203.0.113.7");
    }

    #[test]
    fn timestamp_formats_like_java() {
        let t = Los_Angeles
            .with_ymd_and_hms(2026, 12, 2, 16, 46, 44)
            .unwrap();
        assert_eq!(java_iso_offset(&t), "2026-12-02T16:46:44-08:00");
        let t = t.with_nanosecond(628_467_510).unwrap();
        assert_eq!(java_iso_offset(&t), "2026-12-02T16:46:44.62846751-08:00");
        let summer = Los_Angeles.with_ymd_and_hms(2026, 7, 1, 9, 0, 0).unwrap();
        assert_eq!(java_iso_offset(&summer), "2026-07-01T09:00:00-07:00");
    }

    #[test]
    fn visit_json_field_order_matches_java() {
        let v = Visit {
            device: "d".into(),
            id: "i".into(),
            ip: "p".into(),
            zoned_date_time: "z".into(),
        };
        assert_eq!(
            serde_json::to_string(&v).unwrap(),
            r#"{"device":"d","id":"i","ip":"p","zonedDateTime":"z"}"#
        );
    }
}
