ALTER TABLE mail_notice_batches ADD COLUMN audience jsonb NOT NULL DEFAULT '{"scope":"all","plan_ids":[]}'::jsonb;
