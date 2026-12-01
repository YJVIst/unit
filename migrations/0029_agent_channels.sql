CREATE TABLE agent_config_versions (
 scope text NOT NULL CHECK(scope IN ('all','server','plan')),
 id bigint NOT NULL,
 revision bigint NOT NULL DEFAULT 1,
 PRIMARY KEY(scope,id)
);
CREATE FUNCTION bump_agent_config(kind text, item bigint) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
 IF item IS NULL THEN RETURN; END IF;
 INSERT INTO agent_config_versions(scope,id) VALUES(kind,item)
 ON CONFLICT(scope,id) DO UPDATE SET revision=agent_config_versions.revision+1;
 PERFORM pg_notify('yjunit_agent_change',CASE WHEN kind='all' THEN 'all' ELSE kind||':'||item END);
END $$;
-- NOTIFY is transactional: push only committed authorization/configuration changes.
-- Ordinary counter increments, logins and heartbeats do not rebuild all node configs.
CREATE FUNCTION notify_agent_config() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE r record; plan bigint;
BEGIN
 IF TG_OP='DELETE' THEN r:=OLD; ELSE r:=NEW; END IF;
 IF TG_TABLE_NAME='grants' THEN
  IF TG_OP='UPDATE' AND ROW(OLD.enabled,OLD.plan_id,OLD.expires_at,OLD.quota_bytes,OLD.user_id,OLD.upload+OLD.download>=OLD.quota_bytes)
    IS NOT DISTINCT FROM ROW(NEW.enabled,NEW.plan_id,NEW.expires_at,NEW.quota_bytes,NEW.user_id,NEW.upload+NEW.download>=NEW.quota_bytes) THEN RETURN NULL; END IF;
  PERFORM bump_agent_config('plan',r.plan_id);
  IF TG_OP='UPDATE' AND OLD.plan_id<>NEW.plan_id THEN PERFORM bump_agent_config('plan',OLD.plan_id); END IF;
 ELSIF TG_TABLE_NAME='users' THEN
  IF TG_OP='UPDATE' AND ROW(OLD.enabled,OLD.device_limit) IS NOT DISTINCT FROM ROW(NEW.enabled,NEW.device_limit) THEN RETURN NULL; END IF;
  FOR plan IN SELECT DISTINCT plan_id FROM grants WHERE user_id=r.id LOOP PERFORM bump_agent_config('plan',plan); END LOOP;
 ELSIF TG_TABLE_NAME='proxy_credentials' THEN
  FOR plan IN SELECT DISTINCT plan_id FROM grants WHERE user_id=r.user_id LOOP PERFORM bump_agent_config('plan',plan); END LOOP;
 ELSIF TG_TABLE_NAME='servers' THEN
  IF TG_OP='UPDATE' AND ROW(OLD.enabled,OLD.deleted,OLD.token_hash) IS NOT DISTINCT FROM ROW(NEW.enabled,NEW.deleted,NEW.token_hash) THEN RETURN NULL; END IF;
  PERFORM bump_agent_config('server',r.id);
 ELSIF TG_TABLE_NAME='nodes' THEN
  PERFORM bump_agent_config('server',r.server_id);
  IF TG_OP='UPDATE' AND OLD.server_id<>NEW.server_id THEN PERFORM bump_agent_config('server',OLD.server_id); END IF;
 ELSIF TG_TABLE_NAME='plans' THEN
  PERFORM bump_agent_config('plan',r.id);
 ELSIF TG_TABLE_NAME='node_plans' THEN
  PERFORM bump_agent_config('server',(SELECT server_id FROM nodes WHERE id=r.node_id));
 ELSE
  PERFORM bump_agent_config('all',0);
 END IF;
 RETURN NULL;
END $$;
DO $$ DECLARE t text; BEGIN
 FOREACH t IN ARRAY ARRAY['users','proxy_credentials','servers','nodes','plans','node_plans','access_rules'] LOOP
  EXECUTE format('CREATE TRIGGER agent_config_changed AFTER INSERT OR UPDATE OR DELETE ON %I FOR EACH ROW EXECUTE FUNCTION notify_agent_config()',t);
 END LOOP;
END $$;

-- Skip invoking the PL/pgSQL trigger for ordinary counter increments.
CREATE TRIGGER agent_config_changed AFTER INSERT OR DELETE ON grants
 FOR EACH ROW EXECUTE FUNCTION notify_agent_config();
CREATE TRIGGER agent_config_updated AFTER UPDATE ON grants FOR EACH ROW
 WHEN (ROW(OLD.enabled,OLD.plan_id,OLD.expires_at,OLD.quota_bytes,OLD.user_id,OLD.upload+OLD.download>=OLD.quota_bytes)
 IS DISTINCT FROM ROW(NEW.enabled,NEW.plan_id,NEW.expires_at,NEW.quota_bytes,NEW.user_id,NEW.upload+NEW.download>=NEW.quota_bytes))
 EXECUTE FUNCTION notify_agent_config();

CREATE INDEX grants_user_history ON grants(user_id,plan_id);

-- Lease timestamps change every few seconds. Index the narrow ownership keys instead
-- of rewriting timestamp indexes on every renewal; all lookups already constrain these keys.
DROP INDEX online_user;
CREATE INDEX online_user ON online_devices(user_id);
DROP INDEX online_server_recent;
DROP INDEX node_online_recent;
ALTER TABLE online_devices SET(fillfactor=80);
ALTER TABLE node_online SET(fillfactor=80);
ALTER TABLE usage_cursors SET(fillfactor=80);
ALTER TABLE daily_usage SET(fillfactor=80);
ALTER TABLE grants SET(fillfactor=80);

-- One database round trip, with the same per-user lock and post-lock entitlement check.
-- VOLATILE is required: each internal query takes a fresh READ COMMITTED snapshot.
-- https://www.postgresql.org/docs/current/xfunc-volatility.html
CREATE FUNCTION agent_device_admit(p_server bigint,p_node bigint,p_grant bigint,p_ip inet)
RETURNS boolean LANGUAGE plpgsql VOLATILE SECURITY INVOKER AS $$
DECLARE v_uid bigint; v_limit integer; v_total bigint:=0; v_present boolean:=false; v_allowed boolean;
BEGIN
 SELECT user_id INTO v_uid FROM grants WHERE id=p_grant;
 IF NOT FOUND THEN RETURN false; END IF;
 PERFORM pg_advisory_xact_lock(-v_uid);
 SELECT COALESCE(u.device_limit,p.device_limit) INTO v_limit
 FROM grants g JOIN users u ON u.id=g.user_id JOIN plans p ON p.id=g.plan_id
 WHERE g.id=p_grant AND g.user_id=v_uid AND g.enabled AND u.enabled AND p.enabled
 AND g.expires_at>clock_timestamp() AND g.upload+g.download<g.quota_bytes
 AND EXISTS(SELECT 1 FROM nodes n JOIN node_plans np ON np.node_id=n.id
 JOIN servers s ON s.id=n.server_id
 WHERE s.id=p_server AND s.enabled AND NOT s.deleted AND n.enabled AND NOT n.deleted
 AND np.plan_id=p.id AND (p_node=0 OR n.id=p_node));
 IF NOT FOUND THEN RETURN false; END IF;
 IF v_limit>0 THEN
  SELECT count(DISTINCT ip),COALESCE(bool_or(ip=p_ip),false) INTO v_total,v_present
  FROM online_devices WHERE user_id=v_uid AND admitted AND last_seen>clock_timestamp()-interval '15 seconds';
  IF v_total>v_limit THEN
   WITH excess AS (SELECT ip FROM online_devices WHERE user_id=v_uid AND admitted
     AND last_seen>clock_timestamp()-interval '15 seconds' GROUP BY ip ORDER BY ip OFFSET v_limit)
   UPDATE online_devices SET admitted=false WHERE user_id=v_uid AND ip IN(SELECT ip FROM excess);
   SELECT EXISTS(SELECT 1 FROM online_devices WHERE user_id=v_uid AND ip=p_ip AND admitted
     AND last_seen>clock_timestamp()-interval '15 seconds') INTO v_present;
   v_total:=v_limit;
  END IF;
 END IF;
 v_allowed:=v_limit=0 OR v_present OR v_total<v_limit;
 IF v_allowed THEN
  INSERT INTO online_devices(server_id,user_id,ip,admitted,last_seen)
  VALUES(p_server,v_uid,p_ip,true,clock_timestamp())
  ON CONFLICT(server_id,user_id,ip) DO UPDATE SET admitted=true,last_seen=clock_timestamp();
  IF p_node>0 THEN
   INSERT INTO node_online(node_id,user_id) VALUES(p_node,v_uid)
   ON CONFLICT(node_id,user_id) DO UPDATE SET last_seen=clock_timestamp();
  END IF;
 END IF;
 RETURN v_allowed;
END $$;
