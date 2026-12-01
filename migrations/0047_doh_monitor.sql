-- Local DoH observability and reversible subscription admission freeze.
ALTER TABLE users ADD COLUMN subscription_frozen boolean NOT NULL DEFAULT false;
ALTER TABLE users ADD COLUMN subscription_policy_at timestamptz NOT NULL DEFAULT 'epoch';
CREATE FUNCTION subscription_policy_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NEW.subscription_frozen IS DISTINCT FROM OLD.subscription_frozen OR NEW.enabled IS DISTINCT FROM OLD.enabled THEN
  NEW.subscription_policy_at:=clock_timestamp();
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER subscription_policy_changed BEFORE UPDATE ON users FOR EACH ROW EXECUTE FUNCTION subscription_policy_changed();
CREATE TABLE doh_access_logs (
 id bigserial PRIMARY KEY, bucket timestamptz NOT NULL, key bytea NOT NULL,
 user_id bigint NOT NULL, user_name text NOT NULL, email text NOT NULL, generation bytea NOT NULL,
 client_ip text NOT NULL, client_net text NOT NULL, user_agent text NOT NULL,
 qname text NOT NULL, qtype text NOT NULL, outcome text NOT NULL, hits bigint NOT NULL,
 last_seen timestamptz NOT NULL, UNIQUE(bucket,key)
);
CREATE INDEX doh_logs_time ON doh_access_logs(bucket DESC,id DESC);
CREATE INDEX doh_logs_user_time ON doh_access_logs(user_id,bucket DESC);
CREATE TABLE doh_minute_metrics(bucket timestamptz PRIMARY KEY, queries bigint NOT NULL, successes bigint NOT NULL, dropped bigint NOT NULL);
CREATE TABLE doh_log_batches(id uuid PRIMARY KEY, created_at timestamptz NOT NULL DEFAULT now());
CREATE INDEX doh_batches_created ON doh_log_batches(created_at);
CREATE TABLE doh_alert_rules(
 id bigserial PRIMARY KEY,name text NOT NULL,kind text NOT NULL,window_minutes integer NOT NULL CHECK(window_minutes BETWEEN 1 AND 1440),
 threshold bigint NOT NULL CHECK(threshold BETWEEN 1 AND 1000000000),action text NOT NULL CHECK(action IN('alert','freeze','disable_user')),
 enabled boolean NOT NULL DEFAULT true,deleted boolean NOT NULL DEFAULT false,version bigint NOT NULL DEFAULT 1,
 created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE doh_alerts(
 id bigserial PRIMARY KEY,rule_id bigint NOT NULL,rule_name text NOT NULL,kind text NOT NULL,threshold bigint NOT NULL,window_minutes integer NOT NULL,
 user_id bigint NOT NULL,generation bytea NOT NULL,value bigint NOT NULL,state text NOT NULL DEFAULT 'open',
 first_seen timestamptz NOT NULL DEFAULT now(),last_seen timestamptz NOT NULL DEFAULT now(),
 handled_at timestamptz,ignore_until timestamptz,action text NOT NULL DEFAULT '',note text NOT NULL DEFAULT '',
 version bigint NOT NULL DEFAULT 1, UNIQUE(rule_id,user_id,generation)
);
CREATE INDEX doh_alerts_status ON doh_alerts(state,last_seen DESC,id DESC);

CREATE OR REPLACE FUNCTION notify_agent_config() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE r record; plan bigint;
BEGIN
 IF TG_OP='DELETE' THEN r:=OLD; ELSE r:=NEW; END IF;
 IF TG_TABLE_NAME='grants' THEN
  IF TG_OP='UPDATE' AND ROW(OLD.enabled,OLD.plan_id,OLD.expires_at,OLD.quota_bytes,OLD.user_id,OLD.upload+OLD.download>=OLD.quota_bytes)
    IS NOT DISTINCT FROM ROW(NEW.enabled,NEW.plan_id,NEW.expires_at,NEW.quota_bytes,NEW.user_id,NEW.upload+NEW.download>=NEW.quota_bytes) THEN RETURN NULL; END IF;
  PERFORM bump_agent_config('plan',r.plan_id);
  IF TG_OP='UPDATE' AND OLD.plan_id<>NEW.plan_id THEN PERFORM bump_agent_config('plan',OLD.plan_id); END IF;
 ELSIF TG_TABLE_NAME='users' THEN
  IF TG_OP='UPDATE' AND ROW(OLD.enabled,OLD.device_limit,OLD.subscription_frozen) IS NOT DISTINCT FROM ROW(NEW.enabled,NEW.device_limit,NEW.subscription_frozen) THEN RETURN NULL; END IF;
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
CREATE OR REPLACE FUNCTION agent_device_admit_v2(p_server bigint,p_node bigint,p_grant bigint,p_ip inet,p_token bytea)
RETURNS boolean LANGUAGE plpgsql VOLATILE SECURITY INVOKER AS $$
DECLARE v_uid bigint; v_limit integer; v_total bigint:=0; v_present boolean:=false; v_allowed boolean;
BEGIN
 SELECT user_id INTO v_uid FROM grants WHERE id=p_grant;
 IF NOT FOUND THEN RETURN false; END IF;
 PERFORM pg_advisory_xact_lock(-v_uid);
 SELECT COALESCE(u.device_limit,p.device_limit) INTO v_limit
 FROM grants g JOIN users u ON u.id=g.user_id JOIN plans p ON p.id=g.plan_id
 WHERE g.id=p_grant AND g.user_id=v_uid AND g.enabled AND u.enabled AND NOT u.subscription_frozen AND p.enabled
 AND g.expires_at>clock_timestamp() AND g.upload+g.download<g.quota_bytes
 AND EXISTS(SELECT 1 FROM nodes n JOIN node_plans np ON np.node_id=n.id
 JOIN servers s ON s.id=n.server_id
 WHERE s.id=p_server AND s.token_hash=p_token AND s.enabled AND NOT s.deleted AND n.enabled AND NOT n.deleted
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

CREATE OR REPLACE FUNCTION agent_refresh_devices_v3(p_server bigint, p_devices jsonb, p_wait boolean, p_token bytea)
RETURNS jsonb LANGUAGE plpgsql VOLATILE AS $$
DECLARE
    locked_users bigint[];
    approved bigint[];
    uid bigint;
    deferred_users bigint[] := ARRAY[]::bigint[];
    acquired bigint[] := ARRAY[]::bigint[];
    fallback jsonb;
    item record;
BEGIN
    SELECT array_agg(user_id ORDER BY user_id) INTO locked_users FROM (
        SELECT DISTINCT g.user_id FROM jsonb_to_recordset(p_devices) AS d(grant_id bigint)
        JOIN LATERAL (SELECT user_id FROM grants WHERE id=d.grant_id OFFSET 0) g ON true
    ) users_to_lock;
    IF locked_users IS NULL THEN RETURN jsonb_build_object('approved','[]'::jsonb,'deferred','[]'::jsonb); END IF;
    IF p_wait AND cardinality(locked_users)<>1 THEN RAISE EXCEPTION 'blocking refresh must contain exactly one user'; END IF;
    FOREACH uid IN ARRAY locked_users LOOP
        IF p_wait THEN
            PERFORM pg_advisory_xact_lock(-uid);
            acquired := array_append(acquired, uid);
        ELSIF pg_try_advisory_xact_lock(-uid) THEN
            acquired := array_append(acquired, uid);
        ELSE
            deferred_users := array_append(deferred_users, uid);
        END IF;
    END LOOP;
    locked_users := acquired;
    WITH input AS (SELECT * FROM jsonb_to_recordset(p_devices) AS d(i bigint,grant_id bigint,node_id bigint,ip text)), eligible AS MATERIALIZED (
        SELECT d.*,g.user_id,COALESCE(u.device_limit,p.device_limit) AS lim FROM input d JOIN LATERAL (SELECT * FROM grants WHERE id=d.grant_id OFFSET 0) g ON true JOIN users u ON u.id=g.user_id JOIN plans p ON p.id=g.plan_id WHERE g.enabled AND u.enabled AND NOT u.subscription_frozen AND p.enabled AND g.expires_at>clock_timestamp() AND g.upload+g.download<g.quota_bytes AND EXISTS(SELECT 1 FROM nodes n JOIN node_plans np ON np.node_id=n.id JOIN servers srv ON srv.id=n.server_id WHERE n.server_id=p_server AND srv.enabled AND srv.token_hash=p_token AND NOT srv.deleted AND n.enabled AND NOT n.deleted AND np.plan_id=p.id AND (d.node_id=0 OR n.id=d.node_id)) AND g.user_id=ANY(locked_users)
    ), active AS (
        SELECT user_id,count(*) total FROM (
            SELECT user_id,ip FROM online_devices
            WHERE user_id=ANY(locked_users) AND admitted AND last_seen>clock_timestamp()-interval '15 seconds'
            UNION SELECT user_id,ip::inet FROM eligible
        ) ips GROUP BY user_id
    ), renewed AS (
        INSERT INTO online_devices(server_id,user_id,ip,admitted,last_seen)
        SELECT p_server,e.user_id,e.ip,true,clock_timestamp()
        FROM (SELECT DISTINCT eligible.user_id,eligible.ip::inet AS ip FROM eligible JOIN active USING(user_id)
              WHERE eligible.lim=0 OR active.total<=eligible.lim) e
        ORDER BY e.user_id,e.ip
        ON CONFLICT(server_id,user_id,ip) DO UPDATE SET admitted=true,last_seen=clock_timestamp()
        RETURNING user_id,ip
    ), accepted AS MATERIALIZED (
        SELECT e.* FROM eligible e JOIN renewed r ON r.user_id=e.user_id AND r.ip=e.ip::inet
    ), nodes AS (
        INSERT INTO node_online(node_id,user_id) SELECT DISTINCT node_id,user_id FROM accepted WHERE node_id>0 ORDER BY node_id,user_id
        ON CONFLICT(node_id,user_id) DO UPDATE SET last_seen=clock_timestamp() RETURNING node_id
     ) SELECT COALESCE((SELECT array_agg(i) FROM accepted),ARRAY[]::bigint[]),
        COALESCE((SELECT jsonb_agg(to_jsonb(e) ORDER BY e.i) FROM eligible e WHERE NOT EXISTS(SELECT 1 FROM accepted a WHERE a.i=e.i)),'[]'::jsonb)
      INTO approved,fallback;
    -- Only eligible cap conflicts need the individual arbitration path, within
    -- this same SQL call. Invalid/expired entries never become N network queries.
    FOR item IN SELECT * FROM jsonb_to_recordset(fallback) AS d(i bigint,grant_id bigint,node_id bigint,ip text) ORDER BY i LOOP
        IF agent_device_admit_v2(p_server,item.node_id,item.grant_id,item.ip::inet,p_token) THEN
            approved := array_append(approved,item.i);
        END IF;
    END LOOP;
    RETURN jsonb_build_object('approved',approved,'deferred',COALESCE((
        SELECT jsonb_agg(jsonb_build_object('i',d.i,'user_id',g.user_id) ORDER BY d.i)
        FROM jsonb_to_recordset(p_devices) AS d(i bigint,grant_id bigint)
        JOIN grants g ON g.id=d.grant_id WHERE g.user_id=ANY(deferred_users)
    ),'[]'::jsonb));
END;
$$;
