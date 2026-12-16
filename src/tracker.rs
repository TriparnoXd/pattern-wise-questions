//! Question list, solved toggling, progress and streak.

use crate::{
    AppState,
    auth::{MaybeUser, User, now},
    streak::{self, Streak},
    views,
};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use axum_extra::extract::cookie::CookieJar;
use chrono::{Days, NaiveDate, Utc};
use maud::Html;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// How many days the activity grid covers (12 weeks).
pub const HEATMAP_DAYS: u64 = 84;

#[derive(Debug, Default, Deserialize, Clone)]
pub struct Filter {
    #[serde(default)]
    pub q: String,
    /// "all" (default), "solved" or "unsolved"
    #[serde(default)]
    pub status: String,
}

impl Filter {
    pub fn matches(&self, title: &str, pattern: &str, solved: bool) -> bool {
        let q = self.q.trim().to_lowercase();
        let text_ok = q.is_empty()
            || title.to_lowercase().contains(&q)
            || pattern.to_lowercase().contains(&q);
        let status_ok = match self.status.as_str() {
            "solved" => solved,
            "unsolved" => !solved,
            _ => true,
        };
        text_ok && status_ok
    }
}

pub struct Stats {
    pub solved: usize,
    pub total: usize,
    pub streak: Streak,
    pub today: NaiveDate,
    /// Solve counts per day for the last HEATMAP_DAYS days, oldest first.
    pub heatmap: Vec<(NaiveDate, u32)>,
}

pub struct Progress {
    pub user: Option<User>,
    /// question id -> local date it was solved
    pub solved: HashMap<String, NaiveDate>,
    pub stats: Option<Stats>,
}

impl Progress {
    pub fn pattern_solved(&self, state: &AppState, pattern_idx: usize) -> usize {
        state.questions.catalog.patterns[pattern_idx]
            .questions
            .iter()
            .filter(|q| self.solved.contains_key(&q.id))
            .count()
    }
}

/// The user's time zone: the browser's (sent as the `tz` cookie), else the server default.
pub fn user_tz(state: &AppState, jar: &CookieJar) -> chrono_tz::Tz {
    jar.get("tz")
        .and_then(|c| c.value().parse().ok())
        .unwrap_or(state.config.default_tz)
}

pub fn today_in(tz: chrono_tz::Tz) -> NaiveDate {
    Utc::now().with_timezone(&tz).date_naive()
}

pub async fn load_progress(
    state: &AppState,
    user: Option<User>,
    today: NaiveDate,
) -> sqlx::Result<Progress> {
    let Some(user) = user else {
        return Ok(Progress {
            user: None,
            solved: HashMap::new(),
            stats: None,
        });
    };
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT question_id, solved_on FROM solves WHERE user_id = ?")
            .bind(user.id)
            .fetch_all(&state.db)
            .await?;

    let mut solved = HashMap::new();
    let mut per_day: BTreeMap<NaiveDate, u32> = BTreeMap::new();
    for (qid, day) in rows {
        let Ok(day) = NaiveDate::parse_from_str(&day, "%Y-%m-%d") else {
            continue;
        };
        // Every solve counts toward the streak, but only questions still in
        // the catalog count toward progress.
        *per_day.entry(day).or_default() += 1;
        if state.questions.index.contains_key(&qid) {
            solved.insert(qid, day);
        }
    }
    let days: BTreeSet<NaiveDate> = per_day.keys().copied().collect();
    let start = today
        .checked_sub_days(Days::new(HEATMAP_DAYS - 1))
        .unwrap_or(today);
    let heatmap = start
        .iter_days()
        .take(HEATMAP_DAYS as usize)
        .map(|d| (d, per_day.get(&d).copied().unwrap_or(0)))
        .collect();

    let stats = Stats {
        solved: solved.len(),
        total: state.questions.total(),
        streak: streak::compute(&days, today),
        today,
        heatmap,
    };
    Ok(Progress {
        user: Some(user),
        solved,
        stats: Some(stats),
    })
}

fn server_error(e: impl std::fmt::Display) -> Response {
    tracing::error!("{e}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Something went wrong. Please try again.",
    )
        .into_response()
}

/// GET / : the full page.
pub async fn index(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    jar: CookieJar,
    Query(filter): Query<Filter>,
) -> Response {
    let today = today_in(user_tz(&state, &jar));
    match load_progress(&state, user, today).await {
        Ok(p) => views::page(&state, &p, &filter).into_response(),
        Err(e) => server_error(e),
    }
}

/// GET /questions : just the pattern list, for HTMX search and filters.
pub async fn list(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    jar: CookieJar,
    Query(filter): Query<Filter>,
) -> Response {
    let today = today_in(user_tz(&state, &jar));
    match load_progress(&state, user, today).await {
        Ok(p) => views::pattern_list(&state, &p, &filter).into_response(),
        Err(e) => server_error(e),
    }
}

/// POST /questions/{id}/toggle : mark solved / unsolved.
/// Returns the updated row plus out-of-band swaps for the pattern progress
/// bar and the stats panel.
pub async fn toggle(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    jar: CookieJar,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(user) = user else {
        // Ask HTMX to do a full redirect to the sign-in page.
        return (
            StatusCode::UNAUTHORIZED,
            [("HX-Redirect", "/login")],
            "Sign in first",
        )
            .into_response();
    };
    // Only accept HTMX requests (a simple extra guard on top of SameSite cookies).
    if !headers.contains_key("hx-request") {
        return (StatusCode::BAD_REQUEST, "Expected an HTMX request").into_response();
    }
    let Some(&(pattern_idx, _)) = state.questions.index.get(&id) else {
        return (StatusCode::NOT_FOUND, "Unknown question").into_response();
    };

    let today = today_in(user_tz(&state, &jar));
    let mut tx = match state.db.begin().await {
        Ok(tx) => tx,
        Err(e) => return server_error(e),
    };
    let deleted = sqlx::query("DELETE FROM solves WHERE user_id = ? AND question_id = ?")
        .bind(user.id)
        .bind(&id)
        .execute(&mut *tx)
        .await;
    match deleted {
        Ok(r) if r.rows_affected() == 0 => {
            let inserted = sqlx::query(
                "INSERT OR IGNORE INTO solves (user_id, question_id, solved_at, solved_on) VALUES (?, ?, ?, ?)",
            )
            .bind(user.id)
            .bind(&id)
            .bind(now())
            .bind(today.format("%Y-%m-%d").to_string())
            .execute(&mut *tx)
            .await;
            if let Err(e) = inserted {
                return server_error(e);
            }
        }
        Ok(_) => {}
        Err(e) => return server_error(e),
    }
    if let Err(e) = tx.commit().await {
        return server_error(e);
    }

    match load_progress(&state, Some(user), today).await {
        Ok(p) => toggled_fragment(&state, &p, pattern_idx, &id).into_response(),
        Err(e) => server_error(e),
    }
}

fn toggled_fragment(state: &AppState, p: &Progress, pattern_idx: usize, id: &str) -> Html {
    let (_, q) = state.questions.get(id).expect("checked above");
    maud::html! {
        (views::question_row(q, p))
        (views::pattern_progress(state, p, pattern_idx, true))
        @if let Some(stats) = &p.stats { (views::stats_panel(stats, true)) }
    }
}
