CREATE TABLE IF NOT EXISTS users (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    google_sub  TEXT    NOT NULL UNIQUE,
    email       TEXT    NOT NULL,
    name        TEXT,
    picture     TEXT,
    created_at  INTEGER NOT NULL
);

-- Only a SHA-256 hash of each session token is stored.
CREATE TABLE IF NOT EXISTS sessions (
    token_hash  TEXT    PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at  INTEGER NOT NULL
);

-- One row per solved question. solved_on is the user's local date at the
-- time they ticked it, and is what the streak is computed from.
CREATE TABLE IF NOT EXISTS solves (
    user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    question_id TEXT    NOT NULL,
    solved_at   INTEGER NOT NULL,
    solved_on   TEXT    NOT NULL,
    PRIMARY KEY (user_id, question_id)
);

CREATE INDEX IF NOT EXISTS idx_solves_user_day ON solves(user_id, solved_on);
