CREATE TABLE users (
 id BIGSERIAL PRIMARY KEY,
 email TEXT NOT NULL UNIQUE CHECK(email=lower(email) AND length(email)<=254),
 name TEXT NOT NULL CHECK(char_length(name) BETWEEN 2 AND 32),
 password_hash TEXT NOT NULL,
 role TEXT NOT NULL DEFAULT 'user' CHECK(role IN ('user','admin')),
 enabled BOOLEAN NOT NULL DEFAULT true,
 created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
 last_login_at TIMESTAMPTZ
);
CREATE TABLE sessions (
 id UUID NOT NULL UNIQUE,
 token_hash BYTEA PRIMARY KEY,
 user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
 csrf TEXT NOT NULL,
 ip TEXT NOT NULL,
 user_agent TEXT NOT NULL,
 created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
 expires_at TIMESTAMPTZ NOT NULL DEFAULT now()+interval '8 hours'
);
CREATE INDEX sessions_user ON sessions(user_id);
CREATE INDEX sessions_expiry ON sessions(expires_at);
CREATE TABLE site_settings (
 id BOOLEAN PRIMARY KEY DEFAULT true CHECK(id),
 site_name TEXT NOT NULL DEFAULT 'YJunit',
 registration_open BOOLEAN NOT NULL DEFAULT true,
 announcement TEXT NOT NULL DEFAULT '',
 version BIGINT NOT NULL DEFAULT 1
);
INSERT INTO site_settings(id) VALUES(true);
CREATE TABLE audit_events (
 id BIGSERIAL PRIMARY KEY,
 actor_id BIGINT REFERENCES users(id) ON DELETE SET NULL,
 action TEXT NOT NULL,
 target_id BIGINT,
 ip TEXT NOT NULL,
 created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX audit_created ON audit_events(created_at DESC);
CREATE TABLE rate_limits (
 key TEXT PRIMARY KEY,
 hits INT NOT NULL,
 expires_at TIMESTAMPTZ NOT NULL
);
