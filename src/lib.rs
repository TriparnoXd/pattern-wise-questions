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
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};
use std::{str::FromStr, sync::Arc, time::Duration};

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
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup<F>(lookup: F) -> anyhow::Result<Self>
    where
        F: Fn(&str) -> Option<String>,
    {
        let var = |k: &str| {
            lookup(k).and_then(|v| {
                let t = v.trim();
                (!t.is_empty()).then(|| t.to_string())
            })
        };
        let base_url = var("BASE_URL")
            .unwrap_or_else(|| "http://localhost:3000".into())
            .trim_end_matches('/')
            .to_string();
        let parsed_base = url::Url::parse(&base_url)
            .map_err(|e| anyhow::anyhow!("invalid BASE_URL `{base_url}`: {e}"))?;
        if !matches!(parsed_base.scheme(), "http" | "https") || parsed_base.host_str().is_none() {
            anyhow::bail!("BASE_URL must be an http:// or https:// URL with a host");
        }

        let default_tz = var("DEFAULT_TIMEZONE")
            .unwrap_or_else(|| "Asia/Kolkata".into())
            .parse::<chrono_tz::Tz>()
            .map_err(|e| anyhow::anyhow!("DEFAULT_TIMEZONE: {e}"))?;

        let dev_login = var("DEV_LOGIN").is_some_and(|v| v == "true" || v == "1");
        let local = parsed_base.scheme() == "http"
            && matches!(parsed_base.host_str(), Some("localhost" | "127.0.0.1"));
        if dev_login && !local {
            anyhow::bail!(
                "DEV_LOGIN is only allowed when BASE_URL is http://localhost or http://127.0.0.1"
            );
        }

        let google_client_id = var("GOOGLE_CLIENT_ID").filter(|v| {
            if v == "your-client-id.apps.googleusercontent.com" {
                tracing::warn!(
                    "GOOGLE_CLIENT_ID is still the placeholder from .env.example; ignoring"
                );
                false
            } else {
                true
            }
        });
        let google_client_secret = var("GOOGLE_CLIENT_SECRET").filter(|v| {
            if v == "your-client-secret" {
                tracing::warn!(
                    "GOOGLE_CLIENT_SECRET is still the placeholder from .env.example; ignoring"
                );
                false
            } else {
                true
            }
        });

        Ok(Self {
            google_client_id,
            google_client_secret,
            cookie_secure: parsed_base.scheme() == "https",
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
    let is_memory = url.contains(":memory:");
    let mut opts = SqliteConnectOptions::from_str(url)?
        .create_if_missing(true)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));
    if !is_memory {
        opts = opts.journal_mode(SqliteJournalMode::Wal);
    }
    // A single in-memory database only exists on one connection.
    let max = if is_memory { 1 } else { 5 };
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
        .route("/login", get(auth::login_page).post(auth::login_submit))
        .route(
            "/register",
            get(auth::register_page).post(auth::register_submit),
        )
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(pairs: &[(&str, &str)]) -> anyhow::Result<Config> {
        let map: HashMap<&str, &str> = pairs.iter().copied().collect();
        Config::from_lookup(|k| map.get(k).map(|v| (*v).to_string()))
    }

    #[test]
    fn ignores_example_placeholder_google_credentials() {
        let c = cfg(&[
            (
                "GOOGLE_CLIENT_ID",
                "your-client-id.apps.googleusercontent.com",
            ),
            ("GOOGLE_CLIENT_SECRET", "your-client-secret"),
        ])
        .unwrap();
        assert!(!c.google_configured());
        assert!(c.google_client_id.is_none());
        assert!(c.google_client_secret.is_none());
    }

    #[test]
    fn rejects_spoofed_localhost_for_dev_login() {
        let err = cfg(&[
            ("BASE_URL", "http://localhost.evil.com"),
            ("DEV_LOGIN", "true"),
        ])
        .unwrap_err();
        assert!(err.to_string().contains("DEV_LOGIN"));
    }

    #[test]
    fn rejects_malformed_or_non_http_base_url() {
        assert!(cfg(&[("BASE_URL", "not a url")]).is_err());
        assert!(cfg(&[("BASE_URL", "ftp://example.com")]).is_err());
    }

    #[test]
    fn accepts_valid_localhost_and_https_base_urls() {
        let local = cfg(&[("BASE_URL", "http://127.0.0.1:3000/"), ("DEV_LOGIN", "1")]).unwrap();
        assert_eq!(local.base_url, "http://127.0.0.1:3000");
        assert!(local.dev_login);
        assert!(!local.cookie_secure);

        let prod = cfg(&[
            ("BASE_URL", "https://tracker.example.com/"),
            ("GOOGLE_CLIENT_ID", "1234.apps.googleusercontent.com"),
            ("GOOGLE_CLIENT_SECRET", "GOCSPX-real"),
        ])
        .unwrap();
        assert!(prod.google_configured());
        assert!(prod.cookie_secure);
        assert_eq!(
            prod.redirect_uri(),
            "https://tracker.example.com/auth/google/callback"
        );
    }
}
