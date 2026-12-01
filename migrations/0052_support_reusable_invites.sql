ALTER TABLE users DROP CONSTRAINT users_role_check;
ALTER TABLE users ADD CONSTRAINT users_role_check CHECK (role IN ('user','admin','support'));

ALTER TABLE invite_codes ADD COLUMN use_count BIGINT NOT NULL DEFAULT 0 CHECK (use_count >= 0);
UPDATE invite_codes SET use_count=1 WHERE used_by IS NOT NULL;
