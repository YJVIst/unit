-- Subscription access logs and alerts, independent of private DoH.
CREATE TABLE subscription_access_logs (
 id bigserial PRIMARY KEY, bucket timestamptz NOT NULL, key bytea NOT NULL,
 user_id bigint NOT NULL, user_name text NOT NULL, email text NOT NULL, generation bytea NOT NULL,
 client_ip text NOT NULL, client_net text NOT NULL, user_agent text NOT NULL,
 template text NOT NULL, method text NOT NULL, outcome text NOT NULL, blocked_by text NOT NULL DEFAULT '', http_status integer NOT NULL CHECK(http_status BETWEEN 100 AND 599), hits bigint NOT NULL,
 last_seen timestamptz NOT NULL, UNIQUE(bucket,key)
);
CREATE INDEX subscription_logs_time ON subscription_access_logs(bucket DESC,id DESC);
CREATE INDEX subscription_logs_user_time ON subscription_access_logs(user_id,bucket DESC);
CREATE TABLE subscription_minute_metrics(bucket timestamptz PRIMARY KEY, requests bigint NOT NULL, successes bigint NOT NULL, dropped bigint NOT NULL);
CREATE TABLE subscription_log_batches(id uuid PRIMARY KEY, created_at timestamptz NOT NULL DEFAULT now());
CREATE INDEX subscription_batches_created ON subscription_log_batches(created_at);
CREATE TABLE subscription_alert_rules(
 id bigserial PRIMARY KEY,name text NOT NULL,kind text NOT NULL,window_minutes integer NOT NULL CHECK(window_minutes BETWEEN 1 AND 1440),
 threshold bigint NOT NULL CHECK(threshold BETWEEN 1 AND 1000000000),action text NOT NULL CHECK(action IN('alert','freeze','disable_user')),
 enabled boolean NOT NULL DEFAULT true,deleted boolean NOT NULL DEFAULT false,version bigint NOT NULL DEFAULT 1,
 created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE subscription_alerts(
 id bigserial PRIMARY KEY,rule_id bigint NOT NULL,rule_name text NOT NULL,kind text NOT NULL,threshold bigint NOT NULL,window_minutes integer NOT NULL,
 user_id bigint NOT NULL,generation bytea NOT NULL,value bigint NOT NULL,state text NOT NULL DEFAULT 'open',
 first_seen timestamptz NOT NULL DEFAULT now(),last_seen timestamptz NOT NULL DEFAULT now(),
 handled_at timestamptz,ignore_until timestamptz,action text NOT NULL DEFAULT '',note text NOT NULL DEFAULT '',
 version bigint NOT NULL DEFAULT 1, UNIQUE(rule_id,user_id,generation)
);
CREATE INDEX subscription_alerts_status ON subscription_alerts(state,last_seen DESC,id DESC);


CREATE INDEX subscription_logs_generation_time ON subscription_access_logs(user_id,generation,bucket);
ALTER TABLE subscription_alerts ADD COLUMN evidence_at timestamptz;
ALTER TABLE subscription_alerts ADD COLUMN evidence_from timestamptz;
CREATE TABLE subscription_alert_evidence (
 id bigserial PRIMARY KEY,
 alert_id bigint NOT NULL REFERENCES subscription_alerts(id) ON DELETE CASCADE,
 client_ip text NOT NULL, client_net text NOT NULL, user_agent text NOT NULL,
 template text NOT NULL, method text NOT NULL, outcome text NOT NULL,
 hits bigint NOT NULL, first_seen timestamptz NOT NULL, last_seen timestamptz NOT NULL
);
CREATE INDEX subscription_evidence_alert ON subscription_alert_evidence(alert_id);
