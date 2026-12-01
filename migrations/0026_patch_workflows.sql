ALTER TABLE site_settings ADD COLUMN tos_enabled BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE site_settings ADD COLUMN tos_url TEXT NOT NULL DEFAULT '';
ALTER TABLE payment_attempts ADD COLUMN external_number TEXT;
UPDATE payment_attempts SET external_number=replace(id::text,'-','');
ALTER TABLE payment_attempts ALTER COLUMN external_number SET NOT NULL;
CREATE UNIQUE INDEX payment_attempts_external_number ON payment_attempts(external_number);
ALTER TABLE payment_attempts ADD COLUMN actual_type TEXT;
CREATE INDEX tickets_answered_expiry ON tickets(updated_at,id) WHERE status='answered';
UPDATE auto_renewals SET next_attempt_at=LEAST(last_attempt_at+interval '2 hours',observed_expiry)
WHERE enabled AND status IN ('insufficient','pending_order','unavailable') AND last_attempt_at IS NOT NULL AND observed_expiry>now();
UPDATE auto_renewals SET message=replace(message,'每 5 分钟重试','每 2 小时重试') WHERE message LIKE '%每 5 分钟重试%';
