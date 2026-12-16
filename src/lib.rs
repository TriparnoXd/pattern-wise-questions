pub mod auth;
pub mod data;
pub mod streak;
pub mod tracker;
pub mod views;

use axum::{
    Router,
    http::header,
    response::IntoResponse,
    routing::{get, post},
};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use std::{str::FromStr, sync::Arc};

#[derive(Clone, Debug)]
pub struct Config {
    pub google_client_id: Option<String>,
    pub google_client_secret: Option<String>,
    pub base_url: String,
    pub cookie_secure: bool,
    pub default_tz: chrono_tz::Tz,
    pub dev_login: bool,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let base_url = var("BASE_URL")
            .unwrap_or_else(|| "http://localhost:3000".into())
            .trim_end_matches('/')
            .to_string();
        let default_tz = var("DEFAULT_TIMEZONE")
            .unwrap_or_else(|| "Asia/Kolkata".into())
            .parse::<chrono_tz::Tz>()
            .map_err(|e| anyhow::anyhow!("DEFAULT_TIMEZONE: {e}"))?;
        let dev_login = var("DEV_LOGIN").is_some_and(|v| v == "true" || v == "1");
        let local =
            base_url.starts_with("http://localhost") || base_url.starts_with("http://127.0.0.1");
        if dev_login && !local {
            anyhow::bail!(
                "DEV_LOGIN is only allowed when BASE_URL is http://localhost or http://127.0.0.1"
            );
        }
        Ok(Self {
            google_client_id: var("GOOGLE_CLIENT_ID"),
            google_client_secret: var("GOOGLE_CLIENT_SECRET"),
            cookie_secure: base_url.starts_with("https://"),
            base_url,
            default_tz,
            dev_login,
        })
    }

    pub fn google_configured(&self) -> bool {
        self.google_client_id.is_some() && self.google_client_secret.is_some()
    }

    pub fn redirect_uri(&self) -> String {
        format!("{}/auth/google/callback", self.base_url)
    }
}

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub config: Arc<Config>,
    pub questions: Arc<data::Questions>,
    pub http: reqwest::Client,
}

pub async fn connect_db(url: &str) -> anyhow::Result<SqlitePool> {
    let opts = SqliteConnectOptions::from_str(url)?
        .create_if_missing(true)
        .foreign_keys(true);
    // A single in-memory database only exists on one connection.
    let max = if url.contains(":memory:") { 1 } else { 5 };
    let pool = SqlitePoolOptions::new()
        .max_connections(max)
        .connect_with(opts)
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/", get(tracker::index))
        .route("/questions", get(tracker::list))
        .route("/questions/{id}/toggle", post(tracker::toggle))
        .route("/auth/google/login", get(auth::google_login))
        .route("/auth/google/callback", get(auth::google_callback))
        .route("/auth/dev-login", post(auth::dev_login))
        .route("/logout", post(auth::logout))
        .route("/static/style.css", get(stylesheet))
        .route("/static/htmx.min.js", get(htmx_js))
        .route("/healthz", get(|| async { "ok" }))
        .with_state(state)
}

async fn stylesheet() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        include_str!("../static/style.css"),
    )
}

async fn htmx_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        include_str!("../static/htmx.min.js"),
    )
}
