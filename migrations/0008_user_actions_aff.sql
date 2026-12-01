ALTER TABLE users ADD COLUMN IF NOT EXISTS commission_bps BIGINT CHECK(commission_bps BETWEEN 0 AND 10000), ADD COLUMN IF NOT EXISTS deleted_at TIMESTAMPTZ;
ALTER TABLE orders ADD COLUMN IF NOT EXISTS commission_first_only BOOLEAN NOT NULL DEFAULT false, ADD COLUMN IF NOT EXISTS assigned_by BIGINT REFERENCES users(id);
CREATE INDEX IF NOT EXISTS orders_first_purchase ON orders(user_id,id) WHERE status='paid' AND months>0 AND amount_cents>0;
CREATE INDEX IF NOT EXISTS users_inviter_page ON users(inviter_id,id DESC);
