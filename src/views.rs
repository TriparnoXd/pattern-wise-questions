//! HTML rendering with maud. HTMX attributes drive the interactivity.

use crate::{
    AppState,
    data::Question,
    tracker::{Filter, Progress, Stats},
};
use chrono::Datelike;
use maud::{DOCTYPE, Html, html};
use std::collections::HashMap;

// htmx 2.0.11, vendored in static/ and served by the app.
const HTMX: &str = "/static/htmx.min.js";

// Records the browser's time zone so streak days follow the user's local date.
const TZ_SCRIPT: &str = r#"document.cookie="tz="+Intl.DateTimeFormat().resolvedOptions().timeZone+";path=/;max-age=31536000;samesite=lax";"#;

fn layout(title: &str, user_area: Html, body: Html) -> Html {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (title) }
                link rel="stylesheet" href="/static/style.css";
                script src=(HTMX) defer {}
                script { (Html::from_already_escaped(TZ_SCRIPT.to_string())) }
            }
            body {
                header.topbar {
                    a.brand href="/" { span.logo { "{ }" } "Pattern-wise Questions" }
                    div.user-area { (user_area) }
                }
                main { (body) }
            }
        }
    }
}

pub fn message_page(title: &str, msg: &str) -> Html {
    layout(
        title,
        html! {},
        html! {
            section.card.message {
                h1 { (title) }
                p { (msg) }
                a.button href="/" { "Back to the questions" }
            }
        },
    )
}

fn user_area(state: &AppState, p: &Progress) -> Html {
    html! {
        @if let Some(u) = &p.user {
            @if let Some(pic) = &u.picture {
                img.avatar src=(pic) alt="" referrerpolicy="no-referrer";
            }
            span.user-name { (u.display_name()) }
            form method="post" action="/logout" { button.link-button type="submit" { "Sign out" } }
        } @else {
            (sign_in_buttons(state))
        }
    }
}

fn sign_in_buttons(state: &AppState) -> Html {
    html! {
        @if state.config.google_configured() {
            a.button.google href="/auth/google/login" { (google_icon()) "Sign in with Google" }
        }
        a.button href="/login" { "Sign in" }
        a.button.primary href="/register" { "Create account" }
        @if state.config.dev_login {
            form method="post" action="/auth/dev-login" { button.button.secondary type="submit" { "Dev login" } }
        }
    }
}

pub fn login_page(state: &AppState, email: &str, error: Option<&str>) -> Html {
    layout(
        "Sign in — Pattern-wise Questions",
        html! {},
        html! {
            section.card.auth-card {
                h1 { "Sign in" }
                p.auth-subtitle { "Sign in to track your solved questions and daily streak." }
                @if state.config.google_configured() {
                    a.button.google.full href="/auth/google/login" { (google_icon()) "Sign in with Google" }
                    div.auth-divider { span { "or" } }
                }
                @if let Some(err) = error {
                    div.form-error role="alert" { (err) }
                }
                form.auth-form method="post" action="/login" {
                    div.field {
                        label for="login-email" { "Email" }
                        input id="login-email" type="email" name="email" value=(email) autocomplete="email" required autofocus;
                    }
                    div.field {
                        label for="login-password" { "Password" }
                        input id="login-password" type="password" name="password" autocomplete="current-password" required;
                    }
                    button.button.primary.full type="submit" { "Sign in" }
                }
                @if state.config.dev_login {
                    form.auth-dev method="post" action="/auth/dev-login" {
                        button.button.secondary.full type="submit" { "Dev login" }
                    }
                }
                p.auth-switch {
                    "New here? "
                    a href="/register" { "Create an account" }
                }
            }
        },
    )
}

pub fn register_page(state: &AppState, name: &str, email: &str, error: Option<&str>) -> Html {
    layout(
        "Create account — Pattern-wise Questions",
        html! {},
        html! {
            section.card.auth-card {
                h1 { "Create your account" }
                p.auth-subtitle { "Save your solved questions, per-pattern progress, and daily streak." }
                @if state.config.google_configured() {
                    a.button.google.full href="/auth/google/login" { (google_icon()) "Continue with Google" }
                    div.auth-divider { span { "or" } }
                }
                @if let Some(err) = error {
                    div.form-error role="alert" { (err) }
                }
                form.auth-form method="post" action="/register" {
                    div.field {
                        label for="reg-name" {
                            "Display name "
                            span.muted { "(optional)" }
                        }
                        input id="reg-name" type="text" name="name" value=(name) maxlength="80" autocomplete="name" placeholder="Alex";
                    }
                    div.field {
                        label for="reg-email" { "Email" }
                        input id="reg-email" type="email" name="email" value=(email) autocomplete="email" required;
                    }
                    div.field {
                        label for="reg-password" { "Password" }
                        input id="reg-password" type="password" name="password" minlength="8" maxlength="128" autocomplete="new-password" placeholder="At least 8 characters" required;
                    }
                    button.button.primary.full type="submit" { "Create account" }
                }
                p.auth-switch {
                    "Already a member? "
                    a href="/login" { "Sign in" }
                }
            }
        },
    )
}

fn google_icon() -> Html {
    Html::from_already_escaped(r##"<svg class="g-icon" viewBox="0 0 48 48" aria-hidden="true"><path fill="#EA4335" d="M24 9.5c3.5 0 6.6 1.2 9.1 3.6l6.8-6.8C35.8 2.4 30.3 0 24 0 14.6 0 6.6 5.4 2.6 13.3l7.9 6.2C12.4 13.7 17.7 9.5 24 9.5z"/><path fill="#4285F4" d="M46.1 24.5c0-1.6-.1-3.1-.4-4.5H24v9h12.4c-.5 2.9-2.2 5.3-4.6 6.9l7.4 5.8c4.3-4 6.9-9.9 6.9-17.2z"/><path fill="#FBBC05" d="M10.5 28.5c-.5-1.4-.8-2.9-.8-4.5s.3-3.1.8-4.5l-7.9-6.2C.9 16.6 0 20.2 0 24s.9 7.4 2.6 10.7l7.9-6.2z"/><path fill="#34A853" d="M24 48c6.5 0 11.9-2.1 15.8-5.8l-7.4-5.8c-2.1 1.4-4.8 2.3-8.4 2.3-6.3 0-11.6-4.2-13.5-10l-7.9 6.2C6.6 42.6 14.6 48 24 48z"/></svg>"##.to_string())
}

pub fn page(state: &AppState, p: &Progress, filter: &Filter) -> Html {
    let body = html! {
        @match &p.stats {
            Some(stats) => (stats_panel(stats, false)),
            None => section.card.welcome {
                h1 { "Practice DSA pattern by pattern" }
                p { (state.questions.total()) " questions across " (state.questions.catalog.patterns.len())
                    " patterns, each with direct links. Sign in to tick off what you've solved, see your progress per pattern and keep a daily streak." }
                div.welcome-actions { (sign_in_buttons(state)) }
            },
        }
        (filter_bar(p, filter))
        div id="patterns" { (pattern_list(state, p, filter)) }
        footer.footer {
            "Questions from the "
            a href=(state.questions.catalog.source) target="_blank" rel="noopener" { "DSA patterns cheat sheet" }
            "."
        }
    };
    layout("Pattern-wise Questions", user_area(state, p), body)
}

fn filter_bar(p: &Progress, filter: &Filter) -> Html {
    html! {
        form.filters id="filters" action="/" method="get"
            hx-get="/questions" hx-target="#patterns" hx-trigger="input delay:250ms, change, submit" {
            input type="search" name="q" value=(filter.q) placeholder="Search questions or patterns" aria-label="Search";
            @if p.user.is_some() {
                select name="status" aria-label="Show" {
                    option value="all" selected[filter.status.is_empty() || filter.status == "all"] { "All questions" }
                    option value="unsolved" selected[filter.status == "unsolved"] { "Unsolved" }
                    option value="solved" selected[filter.status == "solved"] { "Solved" }
                }
            }
        }
    }
}

pub fn pattern_list(state: &AppState, p: &Progress, filter: &Filter) -> Html {
    let filtering =
        !filter.q.trim().is_empty() || matches!(filter.status.as_str(), "solved" | "unsolved");
    let mut shown = 0;
    let body = html! {
        @for (idx, pattern) in state.questions.catalog.patterns.iter().enumerate() {
            @let questions: Vec<&Question> = pattern.questions.iter()
                .filter(|q| filter.matches(&q.title, &pattern.name, p.solved.contains_key(&q.id)))
                .collect();
            @if !questions.is_empty() {
                ({ shown += questions.len(); "" })
                details.card.pattern id={"p-" (pattern.id)} open {
                    summary {
                        span.pattern-index { (idx + 1) }
                        h2 { (pattern.name) }
                        (pattern_progress(state, p, idx, false))
                    }
                    ul.q-list {
                        @let mut last_group: Option<&str> = None;
                        @for q in &questions {
                            @if q.subgroup.as_deref() != last_group && q.subgroup.is_some() {
                                li.subgroup { (q.subgroup.as_deref().unwrap_or_default()) }
                            }
                            ({ last_group = q.subgroup.as_deref(); "" })
                            (question_row(q, p))
                        }
                    }
                }
            }
        }
    };
    html! {
        @if shown == 0 {
            p.card.empty { @if filtering { "No questions match that search." } @else { "No questions yet." } }
        } @else {
            (body)
        }
    }
}

pub fn pattern_progress(state: &AppState, p: &Progress, idx: usize, oob: bool) -> Html {
    let pattern = &state.questions.catalog.patterns[idx];
    let total = pattern.questions.len();
    let solved = p.pattern_solved(state, idx);
    html! {
        div.pp id={"pp-" (pattern.id)} hx-swap-oob=[oob.then_some("true")] {
            @if p.user.is_some() {
                span.pp-count { (solved) " / " (total) }
                (bar(solved, total))
            } @else {
                span.pp-count { (total) " questions" }
            }
        }
    }
}

fn bar(done: usize, total: usize) -> Html {
    let pct = if total == 0 {
        0.0
    } else {
        done as f64 * 100.0 / total as f64
    };
    html! {
        div.bar role="progressbar" aria-valuemin="0" aria-valuemax=(total) aria-valuenow=(done) {
            div.fill.complete[done == total && total > 0] style={ "width:" (format!("{pct:.1}")) "%" } {}
        }
    }
}

fn numbered_labels(q: &Question) -> Vec<String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for l in &q.links {
        *counts.entry(&l.label).or_default() += 1;
    }
    let mut seen: HashMap<&str, usize> = HashMap::new();
    q.links
        .iter()
        .map(|l| {
            if counts[l.label.as_str()] > 1 {
                let n = seen.entry(&l.label).or_default();
                *n += 1;
                format!("{} {}", l.label, n)
            } else {
                l.label.clone()
            }
        })
        .collect()
}

pub fn question_row(q: &Question, p: &Progress) -> Html {
    let solved_on = p.solved.get(&q.id);
    let solved = solved_on.is_some();
    let row_id = format!("q-{}", q.id);
    html! {
        li.q-row.solved[solved] id=(row_id) {
            @if p.user.is_some() {
                button.check type="button"
                    hx-post={ "/questions/" (q.id) "/toggle" }
                    hx-target={ "#" (row_id) } hx-swap="outerHTML"
                    aria-pressed=(solved)
                    title=(if solved { "Mark as not solved" } else { "Mark as solved" }) {
                    span.visually-hidden { (if solved { "Solved" } else { "Not solved" }) }
                }
            } @else {
                a.check.locked href="/login" title="Sign in to track" { span.visually-hidden { "Sign in to track" } }
            }
            div.q-main {
                @match q.links.first() {
                    Some(l) => a.q-title href=(l.url) target="_blank" rel="noopener" { (q.title) },
                    None => span.q-title { (q.title) },
                }
                @if let Some(d) = &q.difficulty { span class={"badge " (d)} { (d) } }
                @if let Some(n) = &q.note { span.badge.note { (n) } }
                @if let Some(day) = solved_on { span.solved-on { "solved " (day.format("%b %-d")) } }
            }
            div.q-links {
                @for (link, label) in q.links.iter().zip(numbered_labels(q)) {
                    a.chip href=(link.url) target="_blank" rel="noopener" { (label) }
                }
            }
        }
    }
}

pub fn stats_panel(stats: &Stats, oob: bool) -> Html {
    let s = stats.streak;
    let pct = (stats.solved * 100).checked_div(stats.total).unwrap_or(0);
    html! {
        section.stats id="stats" hx-swap-oob=[oob.then_some("true")] {
            div.card.stat {
                div.stat-label { "Solved" }
                div.stat-value { (stats.solved) span.stat-of { " / " (stats.total) } }
                (bar(stats.solved, stats.total))
                div.stat-hint { (pct) "% of the sheet" }
            }
            div.card.stat.streak.active[s.current > 0] {
                div.stat-label { "Current streak" }
                div.stat-value { (s.current) span.stat-of { (if s.current == 1 { " day" } else { " days" }) } }
                div.stat-hint {
                    @if s.solved_today { "You've solved one today." }
                    @else if s.current > 0 { "Solve one today to keep it going." }
                    @else { "Solve a question to start a streak." }
                }
            }
            div.card.stat {
                div.stat-label { "Longest streak" }
                div.stat-value { (s.longest) span.stat-of { (if s.longest == 1 { " day" } else { " days" }) } }
                div.stat-hint { "Best run so far" }
            }
            div.card.stat.heatmap-card {
                div.stat-label { "Last 12 weeks" }
                (heatmap(stats))
            }
        }
    }
}

fn heatmap(stats: &Stats) -> Html {
    // Pad so the first column starts on a Monday.
    let pad = stats
        .heatmap
        .first()
        .map(|(d, _)| d.weekday().num_days_from_monday())
        .unwrap_or(0);
    html! {
        div.heatmap {
            @for _ in 0..pad { span.cell.pad {} }
            @for (day, n) in &stats.heatmap {
                @let level = match n { 0 => 0, 1 => 1, 2 => 2, 3..=4 => 3, _ => 4 };
                span class={ "cell l" (level) @if *day == stats.today { " today" } }
                    title={ (day.format("%a %b %-d")) ": " (n) " solved" } {}
            }
        }
    }
}
