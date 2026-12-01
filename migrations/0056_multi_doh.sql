-- Preserve the single-server deployment while introducing independently observed targets.
ALTER TABLE doh_deployment ADD COLUMN managed boolean NOT NULL DEFAULT false;
ALTER TABLE doh_deployment ADD COLUMN include_local boolean NOT NULL DEFAULT true;
ALTER TABLE doh_deployment ADD COLUMN active_local boolean NOT NULL DEFAULT true;
ALTER TABLE doh_deployment ADD COLUMN pending boolean NOT NULL DEFAULT false;
ALTER TABLE doh_deployment ADD COLUMN phase text NOT NULL DEFAULT 'ready';
ALTER TABLE doh_deployment ADD COLUMN next_retry timestamptz;
ALTER TABLE doh_deployment ADD COLUMN rollback_records jsonb;
ALTER TABLE doh_deployment ADD COLUMN cert_domain text NOT NULL DEFAULT '';
ALTER TABLE doh_deployment ADD COLUMN cert_expires_at timestamptz;
ALTER TABLE doh_deployment ADD COLUMN cert_retry_at timestamptz;
ALTER TABLE doh_deployment ADD COLUMN acme_credentials text NOT NULL DEFAULT '';
CREATE TABLE doh_targets (
 server_id bigint PRIMARY KEY REFERENCES servers(id),
 selected boolean NOT NULL DEFAULT true, active boolean NOT NULL DEFAULT false,
 published_ip text NOT NULL DEFAULT '',
 last_seen timestamptz, applied_revision text NOT NULL DEFAULT '',
 last_error text NOT NULL DEFAULT '', queued_batches integer NOT NULL DEFAULT 0
);
INSERT INTO doh_targets(server_id,active,last_seen,applied_revision,last_error,queued_batches)
 SELECT server_id,active_server_id IS NOT NULL,last_seen,applied_revision,last_error,queued_batches FROM doh_deployment WHERE server_id IS NOT NULL;
UPDATE doh_targets t SET published_ip=s.host FROM servers s WHERE s.id=t.server_id AND t.active;
ALTER TABLE doh_remote_assignments DROP CONSTRAINT doh_remote_assignments_pkey;
ALTER TABLE doh_remote_assignments ADD PRIMARY KEY(epoch,server_id);
UPDATE doh_deployment d SET managed=d.server_id IS NOT NULL,include_local=d.server_id IS NULL,active_local=d.active_server_id IS NULL,
 local_address=CASE WHEN d.local_address<>'' THEN d.local_address ELSE b.dns_address END,
 phase=CASE WHEN d.server_id IS NOT NULL AND d.active_server_id IS NULL THEN 'draft' ELSE 'ready' END,cert_domain=d.domain,server_id=NULL,active_server_id=NULL FROM builtin_doh_settings b;
CREATE TABLE doh_acme_challenges (
 id bigserial PRIMARY KEY, zone_id text NOT NULL, name text NOT NULL,
 value text NOT NULL, created_at timestamptz NOT NULL DEFAULT now()
);
CREATE OR REPLACE FUNCTION guard_remote_doh_server() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF (NEW.deleted OR NOT NEW.enabled OR NEW.token_hash IS DISTINCT FROM OLD.token_hash)
 AND EXISTS(SELECT 1 FROM doh_targets WHERE server_id=OLD.id)
 THEN RAISE EXCEPTION 'remove server from DoH deployment first' USING ERRCODE='23514'; END IF;
 RETURN NEW;
END $$;
CREATE OR REPLACE FUNCTION guard_remote_doh_port() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NEW.enabled AND NOT NEW.deleted AND NEW.port=443 THEN
  PERFORM id FROM servers WHERE id=NEW.server_id FOR UPDATE;
  IF EXISTS(SELECT 1 FROM doh_targets WHERE server_id=NEW.server_id)
  THEN RAISE EXCEPTION 'port 443 is reserved for DoH' USING ERRCODE='23514'; END IF;
 END IF;
 RETURN NEW;
END $$;
CREATE OR REPLACE FUNCTION guard_remote_doh_domain() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF ROW(NEW.zone_id,NEW.hostname) IS DISTINCT FROM ROW(OLD.zone_id,OLD.hostname)
 AND (EXISTS(SELECT 1 FROM doh_targets) OR EXISTS(SELECT 1 FROM doh_deployment WHERE switching))
 THEN RAISE EXCEPTION 'remove remote DoH targets before changing the domain' USING ERRCODE='23514'; END IF;
 IF NEW.proxied IS DISTINCT FROM OLD.proxied AND EXISTS(SELECT 1 FROM doh_deployment WHERE switching)
 THEN RAISE EXCEPTION 'DoH DNS switch in progress' USING ERRCODE='23514'; END IF;
 RETURN NEW;
END $$;
