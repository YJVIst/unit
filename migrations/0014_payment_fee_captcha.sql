ALTER TABLE payment_methods ADD COLUMN fee_bps INTEGER NOT NULL DEFAULT 0 CHECK(fee_bps BETWEEN 0 AND 10000);
ALTER TABLE orders ADD COLUMN fee_bps INTEGER NOT NULL DEFAULT 0 CHECK(fee_bps BETWEEN 0 AND 10000), ADD COLUMN fee_cents BIGINT NOT NULL DEFAULT 0 CHECK(fee_cents>=0);
ALTER TABLE payment_attempts ADD COLUMN fee_bps INTEGER NOT NULL DEFAULT 0 CHECK(fee_bps BETWEEN 0 AND 10000), ADD COLUMN fee_cents BIGINT NOT NULL DEFAULT 0 CHECK(fee_cents>=0 AND fee_cents<=amount_cents);
CREATE TABLE image_captchas (
 id UUID PRIMARY KEY,
 answer_hash BYTEA NOT NULL CHECK(octet_length(answer_hash)=32),
 ip_hash BYTEA NOT NULL CHECK(octet_length(ip_hash)=32),
 action TEXT NOT NULL CHECK(action IN ('login','register','password_reset')),
 config_version BIGINT NOT NULL,
 expires_at TIMESTAMPTZ NOT NULL DEFAULT (now()+interval '2 minutes')
);
CREATE INDEX image_captchas_expiry ON image_captchas(expires_at);
