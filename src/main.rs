//! API for https://coderprabhu.com: records site visits in MongoDB and serves visitor stats.
//! Rust port of the former Spring Boot app (branch `prerust`); see `docs/RUST_VS_JAVA.md`.

mod device;
mod routes;
mod store;

use std::env;
use std::io::IsTerminal;
use std::net::SocketAddr;
use std::sync::Arc;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use tracing_subscriber::EnvFilter;

use crate::device::DeviceParser;
use crate::routes::AppState;
use crate::store::Store;

const LOCAL_MONGODB_URI: &str = "mongodb://localhost:27017/CoderPraBhuApi";

/// Two worker threads, like the Java app's `server.tomcat.threads.max: 2`; async I/O means
/// two threads still serve many concurrent requests.
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        // Colours only on a terminal; in GKE they would show up as escape codes in the logs.
        .with_ansi(std::io::stdout().is_terminal())
        .init();
    tracing::info!("Starting coderprabhu-api {}", env!("CARGO_PKG_VERSION"));

    let parser = DeviceParser::new()?;
    let store = Store::connect(&mongodb_uri()).await?;
    let app = routes::router(Arc::new(AppState { store, parser }));

    let port: u16 = env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    tracing::info!("Listening on port {port}");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;
    tracing::info!("Stopped");
    Ok(())
}

/// Production (Atlas): built from the same env vars as `application-prod.yaml`, picked when
/// `MONGODB_HOST` is set. Otherwise `MONGODB_URI`, falling back to the local dev database.
fn mongodb_uri() -> String {
    match env::var("MONGODB_HOST") {
        Ok(host) => {
            let var = |name: &str| env::var(name).unwrap_or_default();
            format!(
                "mongodb+srv://{}:{}@{host}/{}?{}",
                encode_userinfo(&var("MONGODB_USER")),
                encode_userinfo(&var("MONGODB_PASSWORD")),
                var("MONGODB_DB_NAME"),
                var("MONGODB_OPTIONS"),
            )
        }
        Err(_) => env::var("MONGODB_URI").unwrap_or_else(|_| LOCAL_MONGODB_URI.to_owned()),
    }
}

/// Everything except RFC 3986 unreserved characters.
const USERINFO: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Percent-encodes a user name or password, so `@`, `:` or `/` in it cannot break the URI.
/// The driver decodes it again.
fn encode_userinfo(s: &str) -> String {
    utf8_percent_encode(s, USERINFO).to_string()
}

/// Kubernetes sends SIGTERM (after the 5s preStop sleep); finish in-flight requests, then exit.
async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.ok();
    };
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sigterm) => {
                sigterm.recv().await;
            }
            Err(_) => std::future::pending().await,
        }
    };
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("Shutdown signal received");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn userinfo_is_percent_encoded() {
        assert_eq!(encode_userinfo("plain-user_1.x~"), "plain-user_1.x~");
        assert_eq!(encode_userinfo("p@ss:w/rd?#%"), "p%40ss%3Aw%2Frd%3F%23%25");
    }
}
