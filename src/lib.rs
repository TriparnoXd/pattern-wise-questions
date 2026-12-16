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
use sqlx::{AnyPool, any::AnyPoolOptions};
use std::{sync::Arc, time::Duration};

/// The database pool. SQLite locally and in tests, Postgres in production (for example Neon on Vercel).
pub type Db = AnyPool;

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
        // On Vercel, fall back to the project's production domain.
        let base_url = var("BASE_URL")
            .or_else(|| var("VERCEL_PROJECT_PRODUCTION_URL").map(|h| format!("https://{h}")))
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
    pub db: Db,
    pub config: Arc<Config>,
    pub questions: Arc<data::Questions>,
    pub http: reqwest::Client,
}

pub async fn connect_db(url: &str) -> anyhow::Result<Db> {
    sqlx::any::install_default_drivers();
    let is_sqlite = url.starts_with("sqlite:");
    // A single in-memory SQLite database only exists on one connection.
    let max = if url.contains(":memory:") { 1 } else { 5 };
    let pool = AnyPoolOptions::new()
        .max_connections(max)
        .acquire_timeout(Duration::from_secs(10))
        .connect(url)
        .await?;
    if is_sqlite {
        sqlx::migrate!("./migrations/sqlite").run(&pool).await?;
    } else {
        sqlx::migrate!("./migrations/postgres").run(&pool).await?;
    }
    Ok(pool)
}

/// Builds the app state from environment variables. Used by both the local
/// server (src/main.rs) and the Vercel function (api/app.rs).
pub async fn state_from_env() -> anyhow::Result<AppState> {
    let config = Config::from_env()?;
    if !config.google_configured() {
        tracing::warn!(
            "GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET not set: Google sign-in is disabled"
        );
    }
    if config.dev_login {
        tracing::warn!(
            "DEV_LOGIN is on: anyone who can reach this server can sign in as the dev user"
        );
    }
    let db_url = std::env::var("DATABASE_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| {
            if std::env::var_os("VERCEL").is_some() {
                // Vercel's disk is read-only apart from /tmp, which is not kept
                // between requests. This only lets the site load until a real
                // Postgres database is connected.
                tracing::warn!(
                    "DATABASE_URL is not set: using a temporary SQLite file, progress will not be kept"
                );
                "sqlite:///tmp/tracker.db?mode=rwc".into()
            } else {
                "sqlite://tracker.db?mode=rwc".into()
            }
        });
    let db = connect_db(&db_url).await?;
    let questions = data::Questions::load()?;
    tracing::info!(
        "loaded {} questions in {} patterns",
        questions.total(),
        questions.catalog.patterns.len()
    );
    Ok(AppState {
        db,
        config: Arc::new(config),
        questions: Arc::new(questions),
        http: reqwest::Client::builder()
            .user_agent("pattern-wise-questions")
            .build()?,
    })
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
        .route("/static/local.js", get(local_js))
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

async fn local_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=300"),
        ],
        include_str!("../static/local.js"),
    )
}
