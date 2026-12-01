ALTER TABLE nodes ADD COLUMN rate_schedule JSONB NOT NULL DEFAULT '{"enabled":false,"windows":[]}'::jsonb CHECK (jsonb_typeof(rate_schedule)='object');
