# pattern-wise-questions

A small tracker for practising DSA **pattern by pattern**. It lists every question from the
*DSA patterns Cheat Sheet* (190 questions across 16 patterns, each with its direct LeetCode / GFG
links), and lets you:

- tick questions off as solved (and untick them),
- see progress for each pattern and overall,
- keep a **daily streak** (current and longest) with a 12-week activity grid,
- search questions (and, when signed in, filter to solved / unsolved).

You don't have to sign in: without an account your progress is kept on your own device (see
[Tracking without signing in](#tracking-without-signing-in)). Signing in with Google keeps it on the
server instead, so it follows you to every device.

**Stack:** Rust ([axum](https://github.com/tokio-rs/axum)) on the server, HTML rendered with
[maud](https://maud.lambda.xyz/), [htmx](https://htmx.org/) for the interactivity (no frontend
build step), [sqlx](https://github.com/launchbadge/sqlx) with SQLite locally and Postgres in production,
and Google sign-in with the
OAuth 2.0 authorization-code flow + PKCE.

## Quick start

You need Rust 1.92 or newer (`rustup update`).

```bash
git clone https://github.com/TriparnoXd/pattern-wise-questions.git
cd pattern-wise-questions
cp .env.example .env        # then fill in the Google values (see below)
cargo run
```

Open <http://localhost:3000>. The SQLite database (`tracker.db`) is created and migrated
automatically on first run.

**Trying it without Google first:** set `DEV_LOGIN=true` in `.env`. A "Dev login" button appears
that signs you in as a local test user. The app refuses to start with this on unless `BASE_URL`
is `http://localhost…`, so it can't be left on in production by accident.

## Setting up Google sign-in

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
4. Copy the **Client ID** and **Client secret** into `.env`:

   ```env
   GOOGLE_CLIENT_ID=1234-abc.apps.googleusercontent.com
   GOOGLE_CLIENT_SECRET=GOCSPX-...
   BASE_URL=http://localhost:3000
   ```

5. Restart `cargo run` and click **Sign in with Google**.

When you deploy, add your public URL as another origin and `https://your-domain/auth/google/callback`
as another redirect URI, and set `BASE_URL=https://your-domain`. The redirect URI the app sends is
always `BASE_URL` + `/auth/google/callback`, and it must match the console exactly.

Never commit `.env`; it's already in `.gitignore`.

## Deploying on Vercel

The app runs on Vercel's Rust runtime as a single function: `api/app.rs` serves the same axum
router as the local server, and `vercel.json` sends every path to it. Vercel functions have no
lasting disk, so in production the app stores users, sessions and progress in Postgres.

1. **Import the repo:** in Vercel, *Add New → Project* and pick this GitHub repo. No build
   settings are needed.
2. **Add a database:** in the project, open *Storage → Create Database* (or *Marketplace*), pick
   **Neon** (Postgres, free plan) and connect it to the project. This sets `DATABASE_URL`.
   The tables are created automatically on first start.
3. **Add the Google values:** in *Settings → Environment Variables*, add `GOOGLE_CLIENT_ID` and
   `GOOGLE_CLIENT_SECRET`. Optionally set `BASE_URL` to your production URL; without it the app
   uses the project's production domain (`https://<project>.vercel.app`).
4. **Allow the Vercel URL in Google:** in the OAuth client, add `https://<project>.vercel.app` to
   *Authorized JavaScript origins* and `https://<project>.vercel.app/auth/google/callback` to
   *Authorized redirect URIs*.
5. **Redeploy** (*Deployments → … → Redeploy*) so the new variables take effect.

## Configuration

| Variable | Default | What it does |
| --- | --- | --- |
| `GOOGLE_CLIENT_ID` | – | OAuth client ID. Sign-in is disabled until this and the secret are set. |
| `GOOGLE_CLIENT_SECRET` | – | OAuth client secret. |
| `BASE_URL` | `http://localhost:3000`, or `https://` + `VERCEL_PROJECT_PRODUCTION_URL` on Vercel | Public URL of the app. Cookies are marked `Secure` when it starts with `https://`. |
| `BIND_ADDR` | `127.0.0.1:3000` | Listen address. If `PORT` is set (most hosts set it), the app listens on `0.0.0.0:$PORT` instead. |
| `DATABASE_URL` | `sqlite://tracker.db?mode=rwc` | `sqlite://…` for a local file, or `postgres://…` (for example Neon on Vercel). |
| `DEFAULT_TIMEZONE` | `Asia/Kolkata` | Time zone for streak days until the browser reports its own. |
| `DEV_LOGIN` | `false` | Local-only test login (see above). |

## Tracking without signing in

Visitors who aren't signed in can still tick questions off. `static/local.js` keeps their progress
on their own device, and the server stores nothing for them:

- Every tick is saved in the browser (`localStorage`), so it is still there next visit on that
  computer or phone. Clearing the browser's site data removes it.
- **Save progress file** writes `pattern-progress.json` to the device. In Chrome and Edge on a
  computer you pick the file once and it is updated after every tick; **Reconnect** on a later
  visit picks it up again (if the file is gone, the page says so and keeps the browser's copy).
  Other browsers, including phone browsers, download a fresh copy each time.
- **Open progress file** loads a saved file back. To move progress between a computer and a phone,
  save the file on one, send it to yourself, and open it on the other.

The file is plain JSON: `{"app": "pattern-wise-questions", "version": 1, "solved": {"<question id>":
"YYYY-MM-DD"}}`. Unknown ids and bad dates are ignored when it is loaded. Streaks use the same
rules as the server below.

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
  main.rs      local server
  lib.rs       config, database, shared state, routes
api/app.rs     Vercel function entry point
  auth.rs      Google OAuth (PKCE), sessions, sign-out, dev login
  tracker.rs   question list, solved toggle, stats
  streak.rs    streak maths (unit-tested)
  views.rs     HTML pages and fragments (maud + htmx attributes)
  data.rs      loads data/questions.json
migrations/    schema for sqlite/ and postgres/
vercel.json    sends every path to the Vercel function
static/        style.css, local.js (no-sign-in tracker) and the vendored htmx.min.js (2.0.11)
scripts/       sheet_to_json.py
tests/         end-to-end route tests
```

## Routes

| Method | Path | |
| --- | --- | --- |
| GET | `/` | Main page (stats, search, all patterns) |
| GET | `/questions?q=&status=` | Pattern list fragment used by search and filters |
| POST | `/questions/{id}/toggle` | Tick / untick; returns the row plus out-of-band updates for the pattern bar and stats |
| GET | `/auth/google/login` | Starts Google sign-in |
| GET | `/auth/google/callback` | Google redirects back here |
| POST | `/logout` | Signs out |
| GET | `/static/local.js` | Tracker script for visitors who aren't signed in |
| GET | `/healthz` | Health check |

## Development

```bash
cargo test     # streak unit tests + end-to-end route tests (in-memory SQLite, no Google needed)
cargo clippy --all-targets

# Run the route tests against Postgres instead (each test empties the tables):
TEST_DATABASE_URL=postgres://user:pass@localhost/tracker_test cargo test --test app -- --test-threads=1
```

## Security notes

- Session tokens are random 256-bit values; only their SHA-256 hash is stored in the database.
- Cookies are `HttpOnly` and `SameSite=Lax`, and `Secure` when `BASE_URL` is https.
- The OAuth flow uses a `state` value and PKCE, and only accepts Google accounts with a verified email.
- The toggle endpoint only accepts htmx requests, on top of the SameSite cookie protection.

Questions are from the
[DSA patterns Cheat Sheet](https://docs.google.com/spreadsheets/d/1T5-nGsJ9WNwna44e9WWRD0jlZIT5KxVOGvylcvvVrY8).
