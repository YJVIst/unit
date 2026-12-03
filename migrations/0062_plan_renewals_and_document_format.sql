ALTER TABLE plans ADD COLUMN renewals_paused boolean NOT NULL DEFAULT false;

-- Previous document readers displayed literal backslash-n as a line break.
-- Keep the original source available and apply that rule only to older bodies.
ALTER TABLE documents ADD COLUMN legacy_line_breaks boolean NOT NULL DEFAULT false;
UPDATE documents SET legacy_line_breaks = true WHERE strpos(body, chr(92) || 'n') > 0;
