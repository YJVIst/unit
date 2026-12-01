ALTER TABLE servers ADD COLUMN enable_bbr boolean NOT NULL DEFAULT false;
ALTER TABLE servers ADD COLUMN network_tuning jsonb NOT NULL DEFAULT '{}'::jsonb;
