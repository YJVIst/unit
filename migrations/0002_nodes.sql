CREATE TABLE servers (
 id BIGSERIAL PRIMARY KEY, name TEXT NOT NULL, host TEXT NOT NULL, ssh_port INT NOT NULL CHECK(ssh_port BETWEEN 1 AND 65535),
 fingerprint TEXT NOT NULL, token_hash BYTEA NOT NULL UNIQUE, enabled BOOLEAN NOT NULL DEFAULT true,
 last_seen TIMESTAMPTZ, agent_version TEXT NOT NULL DEFAULT '', core_version TEXT NOT NULL DEFAULT '',
 desired_revision TEXT NOT NULL DEFAULT '', applied_revision TEXT NOT NULL DEFAULT '', running BOOLEAN NOT NULL DEFAULT false,
 last_error TEXT NOT NULL DEFAULT '', deploy_state TEXT NOT NULL DEFAULT 'pending', deploy_error TEXT NOT NULL DEFAULT '',
 created_at TIMESTAMPTZ NOT NULL DEFAULT now(), deleted BOOLEAN NOT NULL DEFAULT false
);
CREATE TABLE plans (
 id BIGSERIAL PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
 price_cents BIGINT NOT NULL DEFAULT 0 CHECK(price_cents>=0), duration_days INT NOT NULL CHECK(duration_days BETWEEN 1 AND 3650),
 traffic_bytes BIGINT NOT NULL CHECK(traffic_bytes>0), enabled BOOLEAN NOT NULL DEFAULT true, created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE TABLE nodes (
 id BIGSERIAL PRIMARY KEY, server_id BIGINT NOT NULL REFERENCES servers(id), name TEXT NOT NULL,
 address TEXT NOT NULL, port INT NOT NULL CHECK(port BETWEEN 1 AND 65535), sni TEXT NOT NULL,
 insecure BOOLEAN NOT NULL DEFAULT false, padding JSONB NOT NULL DEFAULT '[]',
 cert_mode TEXT NOT NULL CHECK(cert_mode IN('self_signed','acme','uploaded')), cert_domain TEXT NOT NULL,
 acme_email TEXT NOT NULL DEFAULT '', certificate TEXT NOT NULL DEFAULT '', private_key TEXT NOT NULL DEFAULT '',
 cert_sha256 TEXT NOT NULL DEFAULT '', enabled BOOLEAN NOT NULL DEFAULT true, deleted BOOLEAN NOT NULL DEFAULT false,
 created_at TIMESTAMPTZ NOT NULL DEFAULT now(), updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX nodes_port ON nodes(server_id,port) WHERE NOT deleted;
CREATE TABLE node_plans(node_id BIGINT NOT NULL REFERENCES nodes(id),plan_id BIGINT NOT NULL REFERENCES plans(id),PRIMARY KEY(node_id,plan_id));
CREATE INDEX node_plans_plan ON node_plans(plan_id);
CREATE TABLE proxy_credentials (
 user_id BIGINT PRIMARY KEY REFERENCES users(id), password TEXT NOT NULL, token TEXT NOT NULL, token_hash BYTEA NOT NULL UNIQUE
);
CREATE TABLE grants (
 id BIGSERIAL PRIMARY KEY, user_id BIGINT NOT NULL REFERENCES users(id), plan_id BIGINT NOT NULL REFERENCES plans(id),
 quota_bytes BIGINT NOT NULL CHECK(quota_bytes>0), upload BIGINT NOT NULL DEFAULT 0 CHECK(upload>=0), download BIGINT NOT NULL DEFAULT 0 CHECK(download>=0),
 expires_at TIMESTAMPTZ NOT NULL, enabled BOOLEAN NOT NULL DEFAULT true, created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX grants_current ON grants(user_id) WHERE enabled;
CREATE INDEX grants_plan ON grants(plan_id);
CREATE TABLE usage_cursors (
 server_id BIGINT NOT NULL REFERENCES servers(id), run_id UUID NOT NULL, grant_id BIGINT NOT NULL REFERENCES grants(id),
 upload BIGINT NOT NULL DEFAULT 0, download BIGINT NOT NULL DEFAULT 0, updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
 PRIMARY KEY(server_id,run_id,grant_id)
);
CREATE TABLE server_grants(server_id BIGINT NOT NULL REFERENCES servers(id),grant_id BIGINT NOT NULL REFERENCES grants(id),PRIMARY KEY(server_id,grant_id));
