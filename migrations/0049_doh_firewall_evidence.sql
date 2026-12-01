CREATE TABLE doh_firewall (
 id boolean PRIMARY KEY DEFAULT true CHECK(id),
 config jsonb NOT NULL DEFAULT '{"enabled":false,"ua_allow":[],"ua_deny":[],"country_allow":[],"country_deny":[],"empty_ua":"rules","deny_unknown_country":false}',
 version bigint NOT NULL DEFAULT 1
);
INSERT INTO doh_firewall(id) VALUES(true);
ALTER TABLE doh_access_logs ADD COLUMN blocked_by text NOT NULL DEFAULT '';
ALTER TABLE doh_alerts ADD COLUMN evidence_at timestamptz;
ALTER TABLE doh_alerts ADD COLUMN evidence_from timestamptz;
-- Persist the triggering window; resolving/freezing or seven-day log cleanup must not erase evidence.
CREATE TABLE doh_alert_evidence (
 id bigserial PRIMARY KEY,
 alert_id bigint NOT NULL REFERENCES doh_alerts(id) ON DELETE CASCADE,
 client_ip text NOT NULL, client_net text NOT NULL, user_agent text NOT NULL,
 qname text NOT NULL, qtype text NOT NULL, outcome text NOT NULL,
 hits bigint NOT NULL, first_seen timestamptz NOT NULL, last_seen timestamptz NOT NULL
);
CREATE INDEX doh_evidence_alert ON doh_alert_evidence(alert_id);
