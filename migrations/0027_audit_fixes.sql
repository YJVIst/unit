-- Historical accounting remains available after the catalogue entry is removed.
ALTER TABLE grants ADD COLUMN plan_name TEXT NOT NULL DEFAULT '';
UPDATE grants g SET plan_name=p.name FROM plans p WHERE p.id=g.plan_id;
ALTER TABLE grants ALTER COLUMN plan_id DROP NOT NULL;
ALTER TABLE grants DROP CONSTRAINT grants_plan_id_fkey;
ALTER TABLE grants ADD CONSTRAINT grants_plan_id_fkey FOREIGN KEY(plan_id) REFERENCES plans(id) ON DELETE SET NULL;
ALTER TABLE grants ADD CONSTRAINT active_grant_has_plan CHECK(NOT enabled OR plan_id IS NOT NULL);
ALTER TABLE orders DROP CONSTRAINT orders_plan_id_fkey;
ALTER TABLE orders ADD CONSTRAINT orders_plan_id_fkey FOREIGN KEY(plan_id) REFERENCES plans(id) ON DELETE SET NULL;
ALTER TABLE orders DROP CONSTRAINT orders_plan_kind;
ALTER TABLE orders ADD CONSTRAINT orders_plan_kind CHECK(
 (kind='topup' AND plan_id IS NULL) OR
 (kind<>'topup' AND (plan_id IS NOT NULL OR status<>'pending'))
);
-- Clean up previously hidden entries only when deletion is still safe.
DELETE FROM plans p WHERE p.deleted
 AND NOT EXISTS(SELECT 1 FROM grants WHERE plan_id=p.id AND enabled)
 AND NOT EXISTS(SELECT 1 FROM node_plans WHERE plan_id=p.id)
 AND NOT EXISTS(SELECT 1 FROM orders WHERE plan_id=p.id AND status='pending');

ALTER TABLE payment_attempts DROP CONSTRAINT payment_attempts_status_check;
ALTER TABLE payment_attempts ADD CONSTRAINT payment_attempts_status_check CHECK(status IN('pending','cancelled','paid','credited','manual','review','refunded'));
ALTER TABLE payment_attempts ADD COLUMN review_reason TEXT NOT NULL DEFAULT '',
 ADD COLUMN refund_reference TEXT NOT NULL DEFAULT '',
 ADD COLUMN resolved_by BIGINT REFERENCES users(id),
 ADD COLUMN resolved_at TIMESTAMPTZ;

ALTER TABLE mail_jobs ADD COLUMN last_error TEXT NOT NULL DEFAULT '';
CREATE INDEX mail_jobs_active ON mail_jobs(next_at,id) WHERE status IN('pending','sending');
CREATE TABLE mail_notice_batches(
 id UUID PRIMARY KEY,actor_id BIGINT NOT NULL REFERENCES users(id),
 message TEXT NOT NULL,queued BIGINT NOT NULL DEFAULT 0,created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
