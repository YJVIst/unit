-- A single optional remote data plane. Panel-local resolution remains the default.
CREATE TABLE doh_deployment (
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
 server_id bigint REFERENCES servers(id),
 active_server_id bigint REFERENCES servers(id),
 epoch uuid NOT NULL DEFAULT gen_random_uuid(),
 domain text NOT NULL DEFAULT '',
 certificate text NOT NULL DEFAULT '', private_key text NOT NULL DEFAULT '',
 probe_secret text NOT NULL DEFAULT '',
 local_fallback boolean NOT NULL DEFAULT false,
 version bigint NOT NULL DEFAULT 1,
 last_seen timestamptz, applied_revision text NOT NULL DEFAULT '',
 last_error text NOT NULL DEFAULT '', queued_batches integer NOT NULL DEFAULT 0,
 local_address text NOT NULL DEFAULT '',
 switching boolean NOT NULL DEFAULT false,
 updated_at timestamptz NOT NULL DEFAULT now()
);
INSERT INTO doh_deployment(singleton) VALUES(true);
CREATE TABLE doh_remote_assignments (
 epoch uuid PRIMARY KEY, server_id bigint NOT NULL REFERENCES servers(id),
 created_at timestamptz NOT NULL DEFAULT now(), retired_at timestamptz
);
CREATE TABLE doh_snapshot_version(singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton), version bigint NOT NULL DEFAULT 1);
INSERT INTO doh_snapshot_version(singleton) VALUES(true);
CREATE FUNCTION remote_doh_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN UPDATE doh_snapshot_version SET version=version+1; RETURN NULL; END $$;
CREATE TRIGGER remote_doh_users AFTER INSERT OR UPDATE OR DELETE ON builtin_doh_users FOR EACH STATEMENT EXECUTE FUNCTION remote_doh_changed();
CREATE TRIGGER remote_doh_zones AFTER INSERT OR UPDATE OR DELETE ON builtin_doh_zones FOR EACH STATEMENT EXECUTE FUNCTION remote_doh_changed();
CREATE TRIGGER remote_doh_records AFTER INSERT OR UPDATE OR DELETE ON builtin_doh_records FOR EACH STATEMENT EXECUTE FUNCTION remote_doh_changed();
CREATE FUNCTION guard_remote_doh_server() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF (NEW.deleted OR NOT NEW.enabled OR NEW.token_hash IS DISTINCT FROM OLD.token_hash)
    AND EXISTS(SELECT 1 FROM doh_deployment WHERE server_id=OLD.id OR active_server_id=OLD.id)
 THEN RAISE EXCEPTION 'server is assigned to DoH; switch back first' USING ERRCODE='23514'; END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER guard_remote_doh_server BEFORE UPDATE ON servers FOR EACH ROW EXECUTE FUNCTION guard_remote_doh_server();
CREATE FUNCTION guard_remote_doh_port() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NEW.enabled AND NOT NEW.deleted AND NEW.port=443 THEN
  PERFORM id FROM servers WHERE id=NEW.server_id FOR UPDATE;
 END IF;
 IF NEW.enabled AND NOT NEW.deleted AND NEW.port=443
 AND EXISTS(SELECT 1 FROM doh_deployment WHERE server_id=NEW.server_id)
 THEN RAISE EXCEPTION 'port 443 is reserved for DoH' USING ERRCODE='23514'; END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER guard_remote_doh_port BEFORE INSERT OR UPDATE ON nodes FOR EACH ROW EXECUTE FUNCTION guard_remote_doh_port();

ALTER TABLE servers ADD COLUMN doh_capable boolean NOT NULL DEFAULT false;

CREATE FUNCTION guard_remote_doh_domain() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF ROW(NEW.zone_id,NEW.hostname,NEW.proxied) IS DISTINCT FROM ROW(OLD.zone_id,OLD.hostname,OLD.proxied)
 AND EXISTS(SELECT 1 FROM doh_deployment WHERE server_id IS NOT NULL OR switching)
 THEN RAISE EXCEPTION 'switch DoH back locally before changing its provider endpoint' USING ERRCODE='23514'; END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER guard_remote_doh_domain BEFORE UPDATE ON builtin_doh_settings FOR EACH ROW EXECUTE FUNCTION guard_remote_doh_domain();
