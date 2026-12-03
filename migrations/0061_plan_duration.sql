ALTER TABLE plans ALTER COLUMN duration_days SET DEFAULT 30;
UPDATE plans SET duration_days = 30, version = version + 1 WHERE duration_days <> 30;
ALTER TABLE plans ADD CONSTRAINT plans_fixed_duration CHECK (duration_days = 30);
