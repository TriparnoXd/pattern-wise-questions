//! Authentication: email/password member accounts, Google sign-in
//! (OAuth 2.0 authorization code flow with PKCE), and SQLite-backed sessions.

use crate::AppState;
use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng},
};
use axum::{
    extract::{Form, FromRequestParts, Query, State},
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
const MIN_PASSWORD_LEN: usize = 8;
const MAX_PASSWORD_LEN: usize = 128;
const MAX_NAME_CHARS: usize = 80;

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
             WHERE s.token_hash = ? AND s.expires_at > ?",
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

async fn hash_password(password: String) -> anyhow::Result<String> {
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|e| anyhow::anyhow!("password hashing failed: {e}"))
    })
    .await?
}

async fn verify_password(password: String, hash: String) -> bool {
    tokio::task::spawn_blocking(move || {
        let Ok(parsed) = PasswordHash::new(&hash) else {
            return false;
        };
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
    .await
    .unwrap_or(false)
}

fn normalize_email(raw: &str) -> Result<String, &'static str> {
    let email = raw.trim().to_lowercase();
    if email.is_empty() || email.len() > 254 || email.chars().any(char::is_whitespace) {
        return Err("Enter a valid email address.");
    }
    let Some((local, domain)) = email.split_once('@') else {
        return Err("Enter a valid email address.");
    };
    if local.is_empty()
        || domain.contains('@')
        || !domain.contains('.')
        || domain.split('.').any(str::is_empty)
    {
        return Err("Enter a valid email address.");
    }
    Ok(email)
}

fn normalize_name(raw: &str) -> Result<Option<String>, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_NAME_CHARS {
        return Err("Display name must be at most 80 characters.");
    }
    Ok(Some(trimmed.to_string()))
}

fn validate_password(password: &str) -> Result<(), &'static str> {
    if password.len() < MIN_PASSWORD_LEN {
        return Err("Password must be at least 8 characters.");
    }
    if password.len() > MAX_PASSWORD_LEN {
        return Err("Password must be at most 128 characters.");
    }
    Ok(())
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

#[derive(Deserialize)]
pub struct LoginForm {
    email: String,
    password: String,
}

#[derive(Deserialize)]
pub struct RegisterForm {
    #[serde(default)]
    name: String,
    email: String,
    password: String,
}

pub async fn login_page(State(state): State<AppState>, MaybeUser(user): MaybeUser) -> Response {
    if user.is_some() {
        return Redirect::to("/").into_response();
    }
    crate::views::login_page(&state, "", None).into_response()
}

pub async fn login_submit(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<LoginForm>,
) -> Response {
    let email = form.email.trim().to_lowercase();
    let invalid_msg = if state.config.google_configured() {
        "Invalid email or password. If you originally signed up with Google, use \"Sign in with Google\" above."
    } else {
        "Invalid email or password."
    };

    if email.is_empty() || form.password.is_empty() {
        return (
            StatusCode::UNAUTHORIZED,
            crate::views::login_page(&state, &email, Some(invalid_msg)),
        )
            .into_response();
    }

    let row = sqlx::query_as::<_, (i64, Option<String>)>(
        "SELECT id, password_hash FROM users WHERE email = ?",
    )
    .bind(&email)
    .fetch_optional(&state.db)
    .await;

    let (user_id, password_hash) = match row {
        Ok(Some((id, Some(hash)))) => (id, hash),
        Ok(_) => {
            return (
                StatusCode::UNAUTHORIZED,
                crate::views::login_page(&state, &email, Some(invalid_msg)),
            )
                .into_response();
        }
        Err(e) => {
            tracing::error!("member lookup failed: {e}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                crate::views::login_page(
                    &state,
                    &email,
                    Some("Something went wrong. Please try again."),
                ),
            )
                .into_response();
        }
    };

    if !verify_password(form.password, password_hash).await {
        return (
            StatusCode::UNAUTHORIZED,
            crate::views::login_page(&state, &email, Some(invalid_msg)),
        )
            .into_response();
    }

    if let Err(e) = sqlx::query("UPDATE users SET last_login_at = ? WHERE id = ?")
        .bind(now())
        .bind(user_id)
        .execute(&state.db)
        .await
    {
        tracing::warn!("updating last_login_at failed: {e}");
    }

    start_session(&state, jar, user_id).await
}

pub async fn register_page(State(state): State<AppState>, MaybeUser(user): MaybeUser) -> Response {
    if user.is_some() {
        return Redirect::to("/").into_response();
    }
    crate::views::register_page(&state, "", "", None).into_response()
}

pub async fn register_submit(
    State(state): State<AppState>,
    jar: CookieJar,
    Form(form): Form<RegisterForm>,
) -> Response {
    let trimmed_name = form.name.trim().to_string();
    let trimmed_email = form.email.trim().to_lowercase();

    let name = match normalize_name(&form.name) {
        Ok(n) => n,
        Err(msg) => {
            return (
                StatusCode::BAD_REQUEST,
                crate::views::register_page(&state, &trimmed_name, &trimmed_email, Some(msg)),
            )
                .into_response();
        }
    };
    let email = match normalize_email(&form.email) {
        Ok(e) => e,
        Err(msg) => {
            return (
                StatusCode::BAD_REQUEST,
                crate::views::register_page(&state, &trimmed_name, &trimmed_email, Some(msg)),
            )
                .into_response();
        }
    };
    if let Err(msg) = validate_password(&form.password) {
        return (
            StatusCode::BAD_REQUEST,
            crate::views::register_page(&state, &trimmed_name, &email, Some(msg)),
        )
            .into_response();
    }

    let password_hash = match hash_password(form.password).await {
        Ok(h) => h,
        Err(e) => {
            tracing::error!("hashing password failed: {e:#}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                crate::views::register_page(
                    &state,
                    &trimmed_name,
                    &email,
                    Some("Couldn't create your account. Please try again."),
                ),
            )
                .into_response();
        }
    };

    let ts = now();
    let inserted = sqlx::query_scalar::<_, i64>(
        "INSERT INTO users (email, password_hash, name, created_at, last_login_at)
         VALUES (?, ?, ?, ?, ?)
         RETURNING id",
    )
    .bind(&email)
    .bind(&password_hash)
    .bind(&name)
    .bind(ts)
    .bind(ts)
    .fetch_one(&state.db)
    .await;

    match inserted {
        Ok(user_id) => start_session(&state, jar, user_id).await,
        Err(sqlx::Error::Database(db_err)) if db_err.is_unique_violation() => (
            StatusCode::CONFLICT,
            crate::views::register_page(
                &state,
                &trimmed_name,
                &email,
                Some("An account with that email already exists. Try signing in instead."),
            ),
        )
            .into_response(),
        Err(e) => {
            tracing::error!("creating member failed: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                crate::views::register_page(
                    &state,
                    &trimmed_name,
                    &email,
                    Some("Couldn't save your account. Please try again."),
                ),
            )
                .into_response()
        }
    }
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

    if !state.config.google_configured() {
        return (
            jar,
            error_page(
                StatusCode::SERVICE_UNAVAILABLE,
                "Google sign-in isn't set up on this server yet. Set GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET (see the README).",
            ),
        )
            .into_response();
    }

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
            match upsert_google_user(&state, &google_user).await {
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
    let token_resp = state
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
        .await?;
    if !token_resp.status().is_success() {
        let status = token_resp.status();
        let body = token_resp.text().await.unwrap_or_default();
        anyhow::bail!("token endpoint returned {status}: {body}");
    }
    let token: TokenResponse = token_resp.json().await?;

    let user_resp = state
        .http
        .get(GOOGLE_USERINFO_URL)
        .bearer_auth(token.access_token)
        .send()
        .await?;
    if !user_resp.status().is_success() {
        let status = user_resp.status();
        let body = user_resp.text().await.unwrap_or_default();
        anyhow::bail!("userinfo endpoint returned {status}: {body}");
    }
    let user: GoogleUser = user_resp.json().await?;
    Ok(user)
}

async fn upsert_google_user(state: &AppState, u: &GoogleUser) -> sqlx::Result<i64> {
    let mut tx = state.db.begin().await?;
    let email = u.email.trim().to_lowercase();
    let ts = now();

    if let Some(id) = sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE google_sub = ?")
        .bind(&u.sub)
        .fetch_optional(&mut *tx)
        .await?
    {
        sqlx::query(
            "UPDATE users
             SET email = ?, name = COALESCE(?, name), picture = COALESCE(?, picture), last_login_at = ?
             WHERE id = ?",
        )
        .bind(&email)
        .bind(&u.name)
        .bind(&u.picture)
        .bind(ts)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(id);
    }

    if let Some(id) = sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE email = ?")
        .bind(&email)
        .fetch_optional(&mut *tx)
        .await?
    {
        sqlx::query(
            "UPDATE users
             SET google_sub = ?, name = COALESCE(name, ?), picture = COALESCE(picture, ?), last_login_at = ?
             WHERE id = ?",
        )
        .bind(&u.sub)
        .bind(&u.name)
        .bind(&u.picture)
        .bind(ts)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(id);
    }

    let id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO users (google_sub, email, name, picture, created_at, last_login_at)
         VALUES (?, ?, ?, ?, ?, ?)
         RETURNING id",
    )
    .bind(&u.sub)
    .bind(&email)
    .bind(&u.name)
    .bind(&u.picture)
    .bind(ts)
    .bind(ts)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(id)
}

async fn start_session(state: &AppState, jar: CookieJar, user_id: i64) -> Response {
    let token = random_token();
    let max_age = SESSION_DAYS * 24 * 3600;
    let res =
        sqlx::query("INSERT INTO sessions (token_hash, user_id, expires_at) VALUES (?, ?, ?)")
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
    let _ = sqlx::query("DELETE FROM sessions WHERE expires_at <= ?")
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
    match upsert_google_user(&state, &dev).await {
        Ok(id) => start_session(&state, jar, id).await,
        Err(e) => error_page(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

pub async fn logout(State(state): State<AppState>, jar: CookieJar) -> Response {
    if let Some(c) = jar.get(SESSION_COOKIE) {
        let _ = sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, connect_db, data::Questions};
    use std::sync::Arc;

    #[tokio::test]
    async fn google_sign_in_links_existing_member_by_verified_email() {
        let db = connect_db("sqlite::memory:").await.unwrap();
        let state = AppState {
            db: db.clone(),
            config: Arc::new(Config {
                google_client_id: Some("cid".into()),
                google_client_secret: Some("csec".into()),
                base_url: "http://localhost:3000".into(),
                cookie_secure: false,
                default_tz: chrono_tz::Asia::Kolkata,
                dev_login: false,
            }),
            questions: Arc::new(Questions::load().unwrap()),
            http: reqwest::Client::new(),
        };

        let ts = now();
        let member_id = sqlx::query_scalar::<_, i64>(
            "INSERT INTO users (email, password_hash, name, created_at, last_login_at)
             VALUES (?, ?, ?, ?, ?)
             RETURNING id",
        )
        .bind("member@example.com")
        .bind("dummy-hash")
        .bind("Member Name")
        .bind(ts)
        .bind(ts)
        .fetch_one(&db)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO solves (user_id, question_id, solved_at, solved_on)
             VALUES (?, ?, ?, ?)",
        )
        .bind(member_id)
        .bind("two-pointers--triplet-sum-to-zero")
        .bind(ts)
        .bind("2026-12-16")
        .execute(&db)
        .await
        .unwrap();

        let linked_id = upsert_google_user(
            &state,
            &GoogleUser {
                sub: "google-sub-123".into(),
                email: "Member@Example.com".into(),
                email_verified: true,
                name: Some("Google Name".into()),
                picture: Some("https://example.com/pic.png".into()),
            },
        )
        .await
        .unwrap();

        assert_eq!(linked_id, member_id);

        let (sub, name, pic): (Option<String>, Option<String>, Option<String>) =
            sqlx::query_as("SELECT google_sub, name, picture FROM users WHERE id = ?")
                .bind(member_id)
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(sub.as_deref(), Some("google-sub-123"));
        assert_eq!(name.as_deref(), Some("Member Name"));
        assert_eq!(pic.as_deref(), Some("https://example.com/pic.png"));

        let solve_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM solves WHERE user_id = ?")
            .bind(member_id)
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(solve_count, 1);
    }
}
