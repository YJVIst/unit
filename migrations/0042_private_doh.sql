-- Credentials are encrypted by the application's existing data key. No DNS secrets in jobs.
CREATE TABLE private_doh_settings (
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
 enabled boolean NOT NULL DEFAULT false,
 endpoint text NOT NULL DEFAULT '', api_key text NOT NULL DEFAULT '',
 namespace uuid NOT NULL DEFAULT gen_random_uuid(), version bigint NOT NULL DEFAULT 0
);
INSERT INTO private_doh_settings DEFAULT VALUES;
CREATE TABLE private_doh_users (
 user_id bigint PRIMARY KEY,
 desired_version bigint NOT NULL DEFAULT 1, synced_version bigint NOT NULL DEFAULT 0,
 remote_user_id text NOT NULL DEFAULT '', remote_token_id text NOT NULL DEFAULT '',
 credential_hash bytea, doh_url text NOT NULL DEFAULT '', remote_active boolean NOT NULL DEFAULT false,
 zone_ids jsonb NOT NULL DEFAULT '[]',
 next_attempt timestamptz NOT NULL DEFAULT now(), attempts integer NOT NULL DEFAULT 0,
 last_error text NOT NULL DEFAULT '', synced_at timestamptz
);
CREATE INDEX private_doh_due ON private_doh_users(next_attempt,user_id);
CREATE FUNCTION private_doh_enqueue(uid bigint) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
 IF (SELECT enabled FROM private_doh_settings) OR EXISTS(SELECT 1 FROM private_doh_users WHERE user_id=uid) THEN
  INSERT INTO private_doh_users(user_id) VALUES(uid)
  ON CONFLICT(user_id) DO UPDATE SET desired_version=private_doh_users.desired_version+1,
    next_attempt=now(),attempts=0,last_error='';
 END IF;
END $$;
CREATE FUNCTION private_doh_user_event() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF TG_TABLE_NAME='users' THEN
  PERFORM private_doh_enqueue(CASE WHEN TG_OP='DELETE' THEN OLD.id ELSE NEW.id END);
 ELSE
  PERFORM private_doh_enqueue(CASE WHEN TG_OP='DELETE' THEN OLD.user_id ELSE NEW.user_id END);
  IF TG_OP='UPDATE' AND OLD.user_id<>NEW.user_id THEN PERFORM private_doh_enqueue(OLD.user_id); END IF;
 END IF;
 RETURN NULL;
END $$;
CREATE TRIGGER private_doh_user_status AFTER UPDATE OF enabled,deleted_at ON users
 FOR EACH ROW WHEN (OLD.enabled IS DISTINCT FROM NEW.enabled OR OLD.deleted_at IS DISTINCT FROM NEW.deleted_at)
 EXECUTE FUNCTION private_doh_user_event();
CREATE TRIGGER private_doh_user_delete AFTER DELETE ON users FOR EACH ROW EXECUTE FUNCTION private_doh_user_event();
CREATE TRIGGER private_doh_credential_event AFTER INSERT OR DELETE ON proxy_credentials FOR EACH ROW EXECUTE FUNCTION private_doh_user_event();
CREATE TRIGGER private_doh_credential_rotate AFTER UPDATE OF token_hash ON proxy_credentials
 FOR EACH ROW WHEN (OLD.token_hash IS DISTINCT FROM NEW.token_hash) EXECUTE FUNCTION private_doh_user_event();
CREATE TRIGGER private_doh_grant_event AFTER INSERT OR DELETE ON grants FOR EACH ROW EXECUTE FUNCTION private_doh_user_event();
-- Do not enqueue on every traffic report: only a change of eligibility or authorization.
CREATE TRIGGER private_doh_grant_change AFTER UPDATE OF enabled,expires_at,plan_id,user_id,one_time,quota_bytes,upload,download ON grants
 FOR EACH ROW WHEN (OLD.enabled IS DISTINCT FROM NEW.enabled OR OLD.expires_at IS DISTINCT FROM NEW.expires_at
 OR OLD.plan_id IS DISTINCT FROM NEW.plan_id OR OLD.user_id IS DISTINCT FROM NEW.user_id OR OLD.one_time IS DISTINCT FROM NEW.one_time
 OR (OLD.upload::numeric+OLD.download<OLD.quota_bytes) IS DISTINCT FROM (NEW.upload::numeric+NEW.download<NEW.quota_bytes))
 EXECUTE FUNCTION private_doh_user_event();
CREATE FUNCTION private_doh_plan_event() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE pid bigint; uid bigint;
BEGIN
 IF TG_TABLE_NAME='plans' THEN
  pid := CASE WHEN TG_OP='DELETE' THEN OLD.id ELSE NEW.id END;
 ELSE
  pid := CASE WHEN TG_OP='DELETE' THEN OLD.plan_id ELSE NEW.plan_id END;
  IF TG_OP='UPDATE' AND OLD.plan_id<>NEW.plan_id THEN
   FOR uid IN SELECT DISTINCT user_id FROM grants WHERE plan_id=OLD.plan_id AND enabled LOOP PERFORM private_doh_enqueue(uid); END LOOP;
  END IF;
 END IF;
 FOR uid IN SELECT DISTINCT user_id FROM grants WHERE plan_id=pid AND enabled LOOP PERFORM private_doh_enqueue(uid); END LOOP;
 RETURN NULL;
END $$;
CREATE TRIGGER private_doh_plan_change AFTER UPDATE OF enabled,deleted ON plans
 FOR EACH ROW WHEN (OLD.enabled IS DISTINCT FROM NEW.enabled OR OLD.deleted IS DISTINCT FROM NEW.deleted)
 EXECUTE FUNCTION private_doh_plan_event();
CREATE TRIGGER private_doh_node_plans AFTER INSERT OR UPDATE OR DELETE ON node_plans FOR EACH ROW EXECUTE FUNCTION private_doh_plan_event();
CREATE FUNCTION private_doh_nodes_event() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE uid bigint;
BEGIN
 FOR uid IN SELECT DISTINCT g.user_id FROM grants g JOIN node_plans np ON np.plan_id=g.plan_id JOIN nodes n ON n.id=np.node_id
  WHERE g.enabled AND ((TG_TABLE_NAME='nodes' AND n.id=NEW.id) OR (TG_TABLE_NAME='servers' AND n.server_id=NEW.id))
 LOOP PERFORM private_doh_enqueue(uid); END LOOP;
 RETURN NULL;
END $$;
CREATE TRIGGER private_doh_node_change AFTER UPDATE OF address,enabled,deleted,server_id ON nodes
 FOR EACH ROW WHEN (OLD.address IS DISTINCT FROM NEW.address OR OLD.enabled IS DISTINCT FROM NEW.enabled
 OR OLD.deleted IS DISTINCT FROM NEW.deleted OR OLD.server_id IS DISTINCT FROM NEW.server_id)
 EXECUTE FUNCTION private_doh_nodes_event();
CREATE TRIGGER private_doh_server_change AFTER UPDATE OF enabled,deleted ON servers
 FOR EACH ROW WHEN (OLD.enabled IS DISTINCT FROM NEW.enabled OR OLD.deleted IS DISTINCT FROM NEW.deleted)
 EXECUTE FUNCTION private_doh_nodes_event();
