# pattern-wise-questions

A small tracker for practising DSA **pattern by pattern**. It lists every question from the
*DSA patterns Cheat Sheet* (190 questions across 16 patterns, each with its direct LeetCode / GFG
links), and once you sign in (with an email/password account or Google) it lets you:

- tick questions off as solved (and untick them),
- see progress for each pattern and overall,
- keep a **daily streak** (current and longest) with a 12-week activity grid,
- search questions and filter to solved / unsolved.

**Stack:** Rust ([axum](https://github.com/tokio-rs/axum)) on the server, HTML rendered with
[maud](https://maud.lambda.xyz/), [htmx](https://htmx.org/) for the interactivity (no frontend
build step), SQLite via [sqlx](https://github.com/launchbadge/sqlx), Argon2id password hashing for
member accounts, and optional Google sign-in with the OAuth 2.0 authorization-code flow + PKCE.

## Quick start

You need Rust 1.85 or newer (`rustup update`).

```bash
git clone https://github.com/TriparnoXd/pattern-wise-questions.git
cd pattern-wise-questions
cargo run
```

Open <http://localhost:3000>. Member registration (`/register`) and sign-in (`/login`) work out of
the box with no external configuration. The SQLite database (`tracker.db`) is created and migrated
automatically on first run.

**Trying it with one click locally:** copy `.env.example` to `.env` and set `DEV_LOGIN=true`. A
"Dev login" button appears that signs you in as a local test user. The app refuses to start with
this on unless `BASE_URL` uses `http://localhost` or `http://127.0.0.1`, so it can't be left on in
production by accident.

## Member storage

Members, sessions, and solved questions are stored persistently in SQLite (`DATABASE_URL`, default
`sqlite://tracker.db?mode=rwc`, using WAL mode):

- `users`: member accounts (`id`, `email`, `password_hash`, `google_sub`, `name`, `picture`,
  `created_at`, `last_login_at`). Passwords are hashed with Argon2id.
- `sessions`: SHA-256 hashes of active 30-day session cookies.
- `solves`: solved question records per user with local solve date (`solved_on`) for streaks.

To inspect registered members locally:

```bash
sqlite3 tracker.db "SELECT id, email, name, google_sub IS NOT NULL AS has_google, datetime(created_at, 'unixepoch'), datetime(last_login_at, 'unixepoch') FROM users;"
```

## Optional: setting up Google sign-in

If you also want a **Sign in with Google** button alongside email/password accounts:

1. Go to the [Google Cloud Console](https://console.cloud.google.com/) and create a project
   (or pick an existing one).
2. Open **APIs & Services → OAuth consent screen** (shown as *Google Auth Platform* in newer
   consoles). Choose **External**, enter an app name and your email, and save. While the app is in
   *Testing* mode, add your own Google account under **Test users**.
   The app only asks for the `openid`, `email` and `profile` scopes, which don't need Google's
   verification review.
3. Open **APIs & Services → Credentials → Create credentials → OAuth client ID**.
   - Application type: **Web application**
   - Authorized JavaScript origins: `http://localhost:3000`
   - Authorized redirect URIs: `http://localhost:3000/auth/google/callback`
4. Copy `.env.example` to `.env` and fill in the **Client ID** and **Client secret**:

   ```env
   GOOGLE_CLIENT_ID=1234-abc.apps.googleusercontent.com
   GOOGLE_CLIENT_SECRET=GOCSPX-...
   BASE_URL=http://localhost:3000
   ```

5. Restart `cargo run` and click **Sign in with Google**.

If a member first creates an email/password account and later signs in with Google using the same
verified email address, the existing account and solved progress are linked automatically.

When you deploy, add your public URL as another origin and `https://your-domain/auth/google/callback`
as another redirect URI, and set `BASE_URL=https://your-domain`. The redirect URI the app sends is
always `BASE_URL` + `/auth/google/callback`, and it must match the console exactly.

Never commit `.env`; it's already in `.gitignore`.

## Configuration

| Variable | Default | What it does |
| --- | --- | --- |
| `GOOGLE_CLIENT_ID` | – | Optional OAuth client ID. Google sign-in is hidden until this and the secret are set. |
| `GOOGLE_CLIENT_SECRET` | – | Optional OAuth client secret. |
| `BASE_URL` | `http://localhost:3000` | Public URL of the app. Cookies are marked `Secure` when it starts with `https://`. |
| `BIND_ADDR` | `127.0.0.1:3000` | Listen address. If `PORT` is set (most hosts set it), the app listens on `0.0.0.0:$PORT` instead. |
| `DATABASE_URL` | `sqlite://tracker.db?mode=rwc` | SQLite file. |
| `DEFAULT_TIMEZONE` | `Asia/Kolkata` | Time zone for streak days until the browser reports its own. |
| `DEV_LOGIN` | `false` | Local-only test login (see above). |

## How progress and streaks work

- Ticking a question stores it with the **local date** you ticked it on (your browser's time zone
  is sent in a `tz` cookie). Unticking removes it.
- A day counts toward your streak if you ticked at least one question that day.
- **Current streak** is the run of consecutive days ending today. If you haven't solved anything
  yet today, yesterday's streak still shows, so you have until midnight to keep it going.
- **Longest streak** is the best run you've ever had.

## Updating the question list

The questions live in [`data/questions.json`](data/questions.json) and are compiled into the
binary. To refresh them after the sheet changes:

1. Open the sheet → **File → Download → Comma-separated values (.csv)**.
2. Run `python3 scripts/sheet_to_json.py sheet.csv > data/questions.json`.
3. Rebuild. Progress is keyed by question id (`pattern--question-title`), so renamed questions
   start unticked and removed ones simply stop counting toward progress.

## Project layout

```
src/
  main.rs      startup: config, database, server
  lib.rs       config, shared state, routes
  auth.rs      member registration/login (Argon2), Google OAuth (PKCE), sessions, dev login
  tracker.rs   question list, solved toggle, stats
  streak.rs    streak maths (unit-tested)
  views.rs     HTML pages and fragments (maud + htmx attributes)
  data.rs      loads data/questions.json
migrations/    SQLite schema
static/        style.css and the vendored htmx.min.js (2.0.11)
scripts/       sheet_to_json.py
tests/         end-to-end route tests
```

## Routes

| Method | Path | |
| --- | --- | --- |
| GET | `/` | Main page (stats, search, all patterns) |
| GET | `/questions?q=&status=` | Pattern list fragment used by search and filters |
| POST | `/questions/{id}/toggle` | Tick / untick; returns the row plus out-of-band updates for the pattern bar and stats |
| GET / POST | `/login` | Member sign-in page and form submission |
| GET / POST | `/register` | Member account creation page and form submission |
| GET | `/auth/google/login` | Starts Google sign-in |
| GET | `/auth/google/callback` | Google redirects back here |
| POST | `/logout` | Signs out |
| GET | `/healthz` | Health check |

## Development

```bash
cargo fmt --check
cargo test     # streak/config/auth unit tests + end-to-end route tests (in-memory SQLite)
cargo clippy --all-targets -- -D warnings
```

## Security notes

- Member passwords are hashed with Argon2id via the `argon2` crate (`spawn_blocking`).
- Session tokens are random 256-bit values; only their SHA-256 hash is stored in the database.
- Cookies are `HttpOnly` and `SameSite=Lax`, and `Secure` when `BASE_URL` is https.
- The OAuth flow uses a `state` value and PKCE, and only accepts Google accounts with a verified email.
- The toggle endpoint only accepts htmx requests, on top of the SameSite cookie protection.

Questions are from the
[DSA patterns Cheat Sheet](https://docs.google.com/spreadsheets/d/1T5-nGsJ9WNwna44e9WWRD0jlZIT5KxVOGvylcvvVrY8).
