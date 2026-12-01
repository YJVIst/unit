ALTER TABLE users ADD COLUMN two_factor_enabled boolean NOT NULL DEFAULT false;
CREATE TABLE user_second_factors (
 user_id bigint PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
 secret text NOT NULL DEFAULT '', version bigint NOT NULL DEFAULT 0,
 last_counter bigint NOT NULL DEFAULT -1,
 pending_secret text NOT NULL DEFAULT '', pending_session uuid,
 pending_until timestamptz
);
CREATE TABLE second_factor_backups (
 user_id bigint NOT NULL REFERENCES users(id) ON DELETE CASCADE,
 digest bytea NOT NULL, used_at timestamptz,
 PRIMARY KEY(user_id,digest)
);
CREATE TABLE login_challenges (
 token_hash bytea PRIMARY KEY, user_id bigint NOT NULL REFERENCES users(id) ON DELETE CASCADE,
 password_hash text NOT NULL, email text NOT NULL, factor_version bigint NOT NULL,
 ip text NOT NULL, ua_hash bytea NOT NULL, method text NOT NULL,
 expires_at timestamptz NOT NULL DEFAULT now()+interval '5 minutes',
 attempts integer NOT NULL DEFAULT 0
);
CREATE INDEX login_challenges_expiry ON login_challenges(expires_at);
CREATE INDEX login_challenges_user ON login_challenges(user_id);
