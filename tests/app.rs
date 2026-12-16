//! End-to-end tests of the HTTP routes against an in-memory database.
//! Google itself isn't called: sign-in is tested up to the redirect, and member
//! registration/login plus dev-login flows verify persistent progress.

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use pattern_wise_questions::{AppState, Config, app, connect_db, data::Questions};
use std::sync::Arc;
use tower::ServiceExt;

async fn test_app_with(google_configured: bool, dev_login: bool) -> Router {
    let config = Config {
        google_client_id: google_configured.then(|| "test-client-id".into()),
        google_client_secret: google_configured.then(|| "test-secret".into()),
        base_url: "http://localhost:3000".into(),
        cookie_secure: false,
        default_tz: chrono_tz::Asia::Kolkata,
        dev_login,
    };
    let state = AppState {
        db: connect_db("sqlite::memory:").await.unwrap(),
        config: Arc::new(config),
        questions: Arc::new(Questions::load().unwrap()),
        http: reqwest::Client::new(),
    };
    app(state)
}

async fn test_app(dev_login: bool) -> Router {
    test_app_with(true, dev_login).await
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, String) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8_lossy(&body).into_owned())
}

fn get(uri: &str, cookie: Option<&str>) -> Request<Body> {
    let mut b = Request::get(uri);
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    b.body(Body::empty()).unwrap()
}

fn form_post(uri: &str, pairs: &[(&str, &str)], cookie: Option<&str>) -> Request<Body> {
    let encoded: String = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs.iter().copied())
        .finish();
    let mut b =
        Request::post(uri).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    b.body(Body::from(encoded)).unwrap()
}

fn htmx_post(uri: &str, cookie: &str) -> Request<Body> {
    Request::post(uri)
        .header(header::COOKIE, cookie)
        .header("HX-Request", "true")
        .body(Body::empty())
        .unwrap()
}

fn extract_sid(headers: &axum::http::HeaderMap) -> String {
    let set_cookie = headers.get(header::SET_COOKIE).unwrap().to_str().unwrap();
    assert!(set_cookie.contains("HttpOnly"));
    set_cookie.split(';').next().unwrap().to_string()
}

async fn dev_session(app: &Router) -> String {
    let (status, headers, _) = send(
        app,
        Request::post("/auth/dev-login")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    extract_sid(&headers)
}

async fn register_member(app: &Router, name: &str, email: &str, password: &str) -> String {
    let (status, headers, _) = send(
        app,
        form_post(
            "/register",
            &[("name", name), ("email", email), ("password", password)],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    extract_sid(&headers)
}

#[tokio::test]
async fn anonymous_index_lists_all_questions() {
    let app = test_app(false).await;
    let (status, _, body) = send(&app, get("/", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Sign in with Google"));
    assert!(body.contains("Sign in"));
    assert!(body.contains("Create account"));
    assert!(body.contains("Two Pointers"));
    assert!(body.contains("https://leetcode.com/problems/3sum/"));
    assert_eq!(body.matches("class=\"q-row").count(), 190);
    assert!(!body.contains("Dev login"));
}

#[tokio::test]
async fn google_login_redirects_with_pkce_and_state_cookie() {
    let app = test_app(false).await;
    let (status, headers, _) = send(&app, get("/auth/google/login", None)).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let location = headers.get(header::LOCATION).unwrap().to_str().unwrap();
    assert!(location.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
    assert!(location.contains("client_id=test-client-id"));
    assert!(location.contains("code_challenge_method=S256"));
    assert!(
        location.contains("redirect_uri=http%3A%2F%2Flocalhost%3A3000%2Fauth%2Fgoogle%2Fcallback")
    );
    let cookie = headers.get(header::SET_COOKIE).unwrap().to_str().unwrap();
    assert!(cookie.starts_with("oauth_flow=") && cookie.contains("HttpOnly"));
}

#[tokio::test]
async fn google_auth_endpoints_return_503_when_unconfigured() {
    let app = test_app_with(false, false).await;
    let (status, _, index_body) = send(&app, get("/", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!index_body.contains("Sign in with Google"));
    assert!(index_body.contains("Create account"));

    let (status, _, _) = send(&app, get("/auth/google/login", None)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);

    let (status, _, _) = send(
        &app,
        get(
            "/auth/google/callback?code=abc&state=expected",
            Some("oauth_flow=expected.verifier"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn callback_rejects_mismatched_state() {
    let app = test_app(false).await;
    let req = get(
        "/auth/google/callback?code=abc&state=wrong",
        Some("oauth_flow=expected.verifier"),
    );
    let (status, _, body) = send(&app, req).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("didn't match"));
}

#[tokio::test]
async fn dev_login_is_off_by_default() {
    let app = test_app(false).await;
    let (status, _, _) = send(
        &app,
        Request::post("/auth/dev-login")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn toggle_requires_sign_in() {
    let app = test_app(false).await;
    let req = Request::post("/questions/two-pointers--triplet-sum-to-zero/toggle")
        .header("HX-Request", "true")
        .body(Body::empty())
        .unwrap();
    let (status, headers, _) = send(&app, req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers.get("HX-Redirect").unwrap(), "/login");
}

#[tokio::test]
async fn register_login_logout_and_persist_solves() {
    let app = test_app_with(false, false).await;

    let (status, _, reg_html) = send(&app, get("/register", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(reg_html.contains("Create your account"));

    let sid = register_member(&app, "Alice", "Alice@Example.com", "correcthorse").await;

    let (_, _, body) = send(&app, get("/", Some(&sid))).await;
    assert!(body.contains("Alice"));
    assert!(body.contains("0<span class=\"stat-of\"> / 190"));

    // Mark a question solved as Alice.
    let (status, _, frag) = send(
        &app,
        htmx_post("/questions/two-pointers--triplet-sum-to-zero/toggle", &sid),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(frag.contains("aria-pressed=\"true\""));

    // Duplicate registration with same email (different case) returns 409 Conflict.
    let (status, _, dup_body) = send(
        &app,
        form_post(
            "/register",
            &[
                ("name", "Alice 2"),
                ("email", "alice@example.com"),
                ("password", "anotherpass"),
            ],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(dup_body.contains("already exists"));

    // Logout ends session.
    let (status, _, _) = send(
        &app,
        Request::post("/logout")
            .header(header::COOKIE, &sid)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);

    // Wrong password returns 401.
    let (status, _, bad_login) = send(
        &app,
        form_post(
            "/login",
            &[("email", "alice@example.com"), ("password", "wrongpass")],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(bad_login.contains("Invalid email or password"));

    // Case-insensitive email login restores Alice's session and solved progress.
    let (status, headers, _) = send(
        &app,
        form_post(
            "/login",
            &[
                ("email", "  ALICE@example.com "),
                ("password", "correcthorse"),
            ],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let sid2 = extract_sid(&headers);

    let (_, _, body) = send(&app, get("/", Some(&sid2))).await;
    assert!(body.contains("Alice"));
    assert!(body.contains("1<span class=\"stat-of\"> / 190"));
    assert!(body.contains("You've solved one today."));
}

#[tokio::test]
async fn register_validates_email_and_password() {
    let app = test_app_with(false, false).await;

    let (status, _, body) = send(
        &app,
        form_post(
            "/register",
            &[("email", "not-an-email"), ("password", "longenough")],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("valid email"));

    let (status, _, body) = send(
        &app,
        form_post(
            "/register",
            &[("email", "bob@example.com"), ("password", "short")],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("at least 8 characters"));
}

#[tokio::test]
async fn two_members_have_isolated_progress() {
    let app = test_app_with(false, false).await;
    let alice = register_member(&app, "Alice", "alice@example.com", "password1").await;
    let bob = register_member(&app, "Bob", "bob@example.com", "password2").await;

    let (status, _, _) = send(
        &app,
        htmx_post(
            "/questions/two-pointers--triplet-sum-to-zero/toggle",
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (_, _, alice_home) = send(&app, get("/", Some(&alice))).await;
    assert!(alice_home.contains("1<span class=\"stat-of\"> / 190"));

    let (_, _, bob_home) = send(&app, get("/", Some(&bob))).await;
    assert!(bob_home.contains("0<span class=\"stat-of\"> / 190"));
}

#[tokio::test]
async fn solving_updates_progress_and_streak() {
    let app = test_app(true).await;
    let sid = dev_session(&app).await;

    let (_, _, body) = send(&app, get("/", Some(&sid))).await;
    assert!(body.contains("Dev User"));
    assert!(body.contains("0<span class=\"stat-of\"> / 190"));

    // Mark one solved.
    let (status, _, frag) = send(
        &app,
        htmx_post("/questions/two-pointers--triplet-sum-to-zero/toggle", &sid),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(frag.contains("id=\"q-two-pointers--triplet-sum-to-zero\""));
    assert!(frag.contains("aria-pressed=\"true\""));
    assert!(frag.contains("id=\"pp-two-pointers\" hx-swap-oob=\"true\""));
    assert!(frag.contains("1 / 12"));
    assert!(frag.contains("id=\"stats\" hx-swap-oob=\"true\""));
    assert!(frag.contains("You've solved one today."));

    let (_, _, body) = send(&app, get("/", Some(&sid))).await;
    assert!(body.contains("1<span class=\"stat-of\"> / 190"));
    assert!(body.contains("1<span class=\"stat-of\"> day</span>"));

    // Filters.
    let (_, _, solved) = send(&app, get("/questions?status=solved", Some(&sid))).await;
    assert_eq!(solved.matches("class=\"q-row").count(), 1);
    let (_, _, unsolved) = send(&app, get("/questions?status=unsolved", Some(&sid))).await;
    assert_eq!(unsolved.matches("class=\"q-row").count(), 189);
    let (_, _, search) = send(&app, get("/questions?q=koko", Some(&sid))).await;
    assert_eq!(search.matches("class=\"q-row").count(), 1);
    let (_, _, none) = send(&app, get("/questions?q=zzzz", Some(&sid))).await;
    assert!(none.contains("No questions match"));

    // Unmark it again.
    let (_, _, frag) = send(
        &app,
        htmx_post("/questions/two-pointers--triplet-sum-to-zero/toggle", &sid),
    )
    .await;
    assert!(frag.contains("aria-pressed=\"false\""));
    assert!(frag.contains("0 / 12"));
    assert!(frag.contains("Solve a question to start a streak."));
}

#[tokio::test]
async fn toggle_rejects_unknown_question_and_non_htmx() {
    let app = test_app(true).await;
    let sid = dev_session(&app).await;
    let (status, _, _) = send(&app, htmx_post("/questions/nope/toggle", &sid)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let req = Request::post("/questions/two-pointers--triplet-sum-to-zero/toggle")
        .header(header::COOKIE, &sid)
        .body(Body::empty())
        .unwrap();
    let (status, _, _) = send(&app, req).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn logout_ends_session() {
    let app = test_app(true).await;
    let sid = dev_session(&app).await;
    let req = Request::post("/logout")
        .header(header::COOKIE, &sid)
        .body(Body::empty())
        .unwrap();
    let (status, _, _) = send(&app, req).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_, _, body) = send(&app, get("/", Some(&sid))).await;
    assert!(body.contains("Sign in with Google"));
}
