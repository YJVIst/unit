ALTER TABLE plans ADD COLUMN deleted BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE plans ADD CONSTRAINT plans_deleted_inactive CHECK (NOT deleted OR (NOT enabled AND NOT listed));
