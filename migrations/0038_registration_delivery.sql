-- Existing challenges remain usable but are never re-sent without an encrypted code.
ALTER TABLE email_codes
    ADD COLUMN encrypted_code TEXT NOT NULL DEFAULT '',
    ADD COLUMN delivery_attempts INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN next_delivery TIMESTAMPTZ NOT NULL DEFAULT now(),
    ADD COLUMN delivered BOOLEAN NOT NULL DEFAULT true;
CREATE INDEX email_codes_delivery ON email_codes(next_delivery)
    WHERE NOT delivered AND delivery_attempts < 3;
