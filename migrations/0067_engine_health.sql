ALTER TABLE servers
 ADD COLUMN engine_report jsonb,
 ADD COLUMN engine_restarts jsonb NOT NULL DEFAULT '{}';
