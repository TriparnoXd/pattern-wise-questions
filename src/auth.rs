//! Google sign-in (OAuth 2.0 authorization code flow with PKCE) and
//! cookie sessions backed by SQLite.

use crate::AppState;
use axum::{
    extract::{FromRequestParts, Query, State},
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Redirect, Response},
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::convert::Infallible;

const SESSION_COOKIE: &str = "sid";
const FLOW_COOKIE: &str = "oauth_flow";
const SESSION_DAYS: i64 = 30;

const GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GOOGLE_USERINFO_URL: &str = "https://openidconnect.googleapis.com/v1/userinfo";

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct User {
    pub id: i64,
    pub email: String,
    pub name: Option<String>,
    pub picture: Option<String>,
}

impl User {
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.email)
    }
}

/// The signed-in user, if any.
pub struct MaybeUser(pub Option<User>);

impl FromRequestParts<AppState> for MaybeUser {
    type Rejection = Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let jar = CookieJar::from_headers(&parts.headers);
        let Some(token) = jar.get(SESSION_COOKIE).map(|c| c.value().to_owned()) else {
            return Ok(MaybeUser(None));
        };
        let user = sqlx::query_as::<_, User>(
            "SELECT u.id, u.email, u.name, u.picture FROM sessions s
             JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = $1 AND s.expires_at > $2",
        )
        .bind(hash(&token))
        .bind(now())
        .fetch_optional(&state.db)
        .await
        .unwrap_or_else(|e| {
            tracing::error!("session lookup failed: {e}");
            None
        });
        Ok(MaybeUser(user))
    }
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn random_token() -> String {
    let bytes: [u8; 32] = rand::random();
    URL_SAFE_NO_PAD.encode(bytes)
}

fn hash(value: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(value.as_bytes()))
}

fn cookie(
    state: &AppState,
    name: &'static str,
    value: String,
    path: &'static str,
    max_age_secs: i64,
) -> Cookie<'static> {
    Cookie::build((name, value))
        .path(path)
        .http_only(true)
        .secure(state.config.cookie_secure)
        .same_site(SameSite::Lax)
        .max_age(time_duration(max_age_secs))
        .build()
}

fn time_duration(secs: i64) -> time::Duration {
    time::Duration::seconds(secs)
}

fn error_page(status: StatusCode, msg: &str) -> Response {
    (status, crate::views::message_page("Sign-in problem", msg)).into_response()
}

/// Step 1: send the browser to Google's consent screen.
pub async fn google_login(State(state): State<AppState>, jar: CookieJar) -> Response {
    let Some(client_id) = state
        .config
        .google_client_id
        .as_deref()
        .filter(|_| state.config.google_configured())
    else {
        return error_page(
            StatusCode::SERVICE_UNAVAILABLE,
            "Google sign-in isn't set up on this server yet. Set GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET (see the README).",
        );
    };
    let csrf_state = random_token();
    let verifier = random_token();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));

    let mut url = url::Url::parse(GOOGLE_AUTH_URL).expect("valid url");
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", &state.config.redirect_uri())
        .append_pair("response_type", "code")
        .append_pair("scope", "openid email profile")
        .append_pair("state", &csrf_state)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("prompt", "select_account");

    let flow = cookie(
        &state,
        FLOW_COOKIE,
        format!("{csrf_state}.{verifier}"),
        "/auth",
        600,
    );
    (jar.add(flow), Redirect::to(url.as_str())).into_response()
}

#[derive(Deserialize)]
pub struct CallbackParams {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
}

#[derive(Deserialize)]
struct GoogleUser {
    sub: String,
    email: String,
    #[serde(default)]
    email_verified: bool,
    name: Option<String>,
    picture: Option<String>,
}

/// Step 2: Google redirects back here with a one-time code.
pub async fn google_callback(
    State(state): State<AppState>,
    jar: CookieJar,
    Query(params): Query<CallbackParams>,
) -> Response {
    let flow = jar.get(FLOW_COOKIE).map(|c| c.value().to_owned());
    let jar = jar.remove(Cookie::build(FLOW_COOKIE).path("/auth"));

    if let Some(err) = params.error {
        let msg = if err == "access_denied" {
            "You cancelled Google sign-in."
        } else {
            "Google returned an error during sign-in."
        };
        return (jar, error_page(StatusCode::BAD_REQUEST, msg)).into_response();
    }
    let (Some(code), Some(returned_state), Some(flow)) = (params.code, params.state, flow) else {
        return (
            jar,
            error_page(
                StatusCode::BAD_REQUEST,
                "The sign-in link is incomplete or expired. Please try again.",
            ),
        )
            .into_response();
    };
    let Some((expected_state, verifier)) = flow.split_once('.') else {
        return (
            jar,
            error_page(
                StatusCode::BAD_REQUEST,
                "The sign-in link expired. Please try again.",
            ),
        )
            .into_response();
    };
    if returned_state != expected_state {
        return (
            jar,
            error_page(
                StatusCode::BAD_REQUEST,
                "The sign-in state didn't match. Please try again.",
            ),
        )
            .into_response();
    }

    match exchange_and_fetch(&state, &code, verifier).await {
        Ok(google_user) if google_user.email_verified => {
            match upsert_user(&state, &google_user).await {
                Ok(user_id) => start_session(&state, jar, user_id).await,
                Err(e) => {
                    tracing::error!("saving user failed: {e}");
                    (
                        jar,
                        error_page(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "Couldn't save your account. Please try again.",
                        ),
                    )
                        .into_response()
                }
            }
        }
        Ok(_) => (
            jar,
            error_page(
                StatusCode::FORBIDDEN,
                "Your Google email address isn't verified.",
            ),
        )
            .into_response(),
        Err(e) => {
            tracing::error!("google sign-in failed: {e:#}");
            (
                jar,
                error_page(
                    StatusCode::BAD_GATEWAY,
                    "Couldn't finish signing in with Google. Please try again.",
                ),
            )
                .into_response()
        }
    }
}

async fn exchange_and_fetch(
    state: &AppState,
    code: &str,
    verifier: &str,
) -> anyhow::Result<GoogleUser> {
    let cfg = &state.config;
    let token: TokenResponse = state
        .http
        .post(GOOGLE_TOKEN_URL)
        .form(&[
            ("code", code),
            (
                "client_id",
                cfg.google_client_id.as_deref().unwrap_or_default(),
            ),
            (
                "client_secret",
                cfg.google_client_secret.as_deref().unwrap_or_default(),
            ),
            ("redirect_uri", cfg.redirect_uri().as_str()),
            ("grant_type", "authorization_code"),
            ("code_verifier", verifier),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let user = state
        .http
        .get(GOOGLE_USERINFO_URL)
        .bearer_auth(token.access_token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(user)
}

async fn upsert_user(state: &AppState, u: &GoogleUser) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO users (google_sub, email, name, picture, created_at) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT(google_sub) DO UPDATE SET email = excluded.email, name = excluded.name, picture = excluded.picture
         RETURNING id",
    )
    .bind(&u.sub)
    .bind(&u.email)
    .bind(&u.name)
    .bind(&u.picture)
    .bind(now())
    .fetch_one(&state.db)
    .await
}

async fn start_session(state: &AppState, jar: CookieJar, user_id: i64) -> Response {
    let token = random_token();
    let max_age = SESSION_DAYS * 24 * 3600;
    let res =
        sqlx::query("INSERT INTO sessions (token_hash, user_id, expires_at) VALUES ($1, $2, $3)")
            .bind(hash(&token))
            .bind(user_id)
            .bind(now() + max_age)
            .execute(&state.db)
            .await;
    if let Err(e) = res {
        tracing::error!("creating session failed: {e}");
        return error_page(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Couldn't start your session. Please try again.",
        );
    }
    // Housekeeping: drop expired sessions.
    let _ = sqlx::query("DELETE FROM sessions WHERE expires_at <= $1")
        .bind(now())
        .execute(&state.db)
        .await;
    (
        jar.add(cookie(state, SESSION_COOKIE, token, "/", max_age)),
        Redirect::to("/"),
    )
        .into_response()
}

/// Local testing only (DEV_LOGIN=true and BASE_URL on localhost).
pub async fn dev_login(State(state): State<AppState>, jar: CookieJar) -> Response {
    if !state.config.dev_login {
        return StatusCode::NOT_FOUND.into_response();
    }
    let dev = GoogleUser {
        sub: "dev-user".into(),
        email: "dev@localhost".into(),
        email_verified: true,
        name: Some("Dev User".into()),
        picture: None,
    };
    match upsert_user(&state, &dev).await {
        Ok(id) => start_session(&state, jar, id).await,
        Err(e) => error_page(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn logout(State(state): State<AppState>, jar: CookieJar) -> Response {
    if let Some(c) = jar.get(SESSION_COOKIE) {
        let _ = sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
            .bind(hash(c.value()))
            .execute(&state.db)
            .await;
    }
    (
        jar.remove(Cookie::build(SESSION_COOKIE).path("/")),
        Redirect::to("/"),
    )
        .into_response()
}
