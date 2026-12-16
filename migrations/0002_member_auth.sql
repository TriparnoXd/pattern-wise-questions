-- Support both email/password member accounts and Google OAuth sign-in
-- while preserving existing users, sessions, and solved progress.

CREATE TABLE _tmp_users AS
SELECT id, google_sub, email, name, picture, created_at FROM users;

CREATE TABLE _tmp_sessions AS
SELECT token_hash, user_id, expires_at FROM sessions;

CREATE TABLE _tmp_solves AS
SELECT user_id, question_id, solved_at, solved_on FROM solves;

DROP TABLE solves;
DROP TABLE sessions;
DROP TABLE users;

CREATE TABLE users (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    google_sub     TEXT    UNIQUE,
    email          TEXT    NOT NULL UNIQUE COLLATE NOCASE,
    password_hash  TEXT,
    name           TEXT,
    picture        TEXT,
    created_at     INTEGER NOT NULL,
    last_login_at  INTEGER
);

INSERT INTO users (id, google_sub, email, password_hash, name, picture, created_at, last_login_at)
SELECT id, google_sub, lower(trim(email)), NULL, name, picture, created_at, created_at
FROM _tmp_users;

CREATE TABLE sessions (
    token_hash  TEXT    PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at  INTEGER NOT NULL
);

CREATE TABLE solves (
    user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    question_id TEXT    NOT NULL,
    solved_at   INTEGER NOT NULL,
    solved_on   TEXT    NOT NULL,
    PRIMARY KEY (user_id, question_id)
);

CREATE INDEX idx_solves_user_day ON solves(user_id, solved_on);

INSERT INTO sessions (token_hash, user_id, expires_at)
SELECT token_hash, user_id, expires_at FROM _tmp_sessions;

INSERT INTO solves (user_id, question_id, solved_at, solved_on)
SELECT user_id, question_id, solved_at, solved_on FROM _tmp_solves;

DROP TABLE _tmp_solves;
DROP TABLE _tmp_sessions;
DROP TABLE _tmp_users;
