-- Prices are in wallet cents per 2^30 billed bytes. Grants retain the terms
-- accepted at activation, including when a node reports late after a plan change.
ALTER TABLE plans
 ADD COLUMN metered_rate bigint NOT NULL DEFAULT 0 CHECK (metered_rate BETWEEN 0 AND 100000000),
 ADD COLUMN metered_min bigint NOT NULL DEFAULT 0 CHECK (metered_min BETWEEN 0 AND 100000000000),
 ADD CHECK ((metered_rate=0 AND metered_min=0) OR
            (metered_rate>0 AND metered_min>0 AND prices='{}' AND NOT renewals_paused));
ALTER TABLE grants
 ADD COLUMN metered_rate bigint NOT NULL DEFAULT 0,
 ADD COLUMN metered_min bigint NOT NULL DEFAULT 0,
 ADD COLUMN metered_paused boolean NOT NULL DEFAULT false,
 ADD CHECK ((metered_rate=0 AND metered_min=0 AND NOT metered_paused) OR
            (metered_rate>0 AND metered_min>0 AND one_time));
ALTER TABLE users ADD COLUMN metered_remainder bigint NOT NULL DEFAULT 0
 CHECK (metered_remainder>=0 AND metered_remainder<1073741824);
ALTER TABLE balance_ledger ADD COLUMN metered_grant_id bigint REFERENCES grants(id) ON DELETE SET NULL;
CREATE INDEX grants_metered_wallet ON grants(user_id) WHERE metered_rate>0 AND NOT metered_paused;

CREATE FUNCTION grant_has_traffic(g grants) RETURNS boolean LANGUAGE sql IMMUTABLE AS $$
 SELECT CASE WHEN g.metered_rate>0 THEN NOT g.metered_paused
             ELSE g.upload::numeric+g.download<g.quota_bytes END
$$;

-- Hide the legacy positive quota required by the storage schema.
CREATE OR REPLACE FUNCTION grant_public(g grants) RETURNS jsonb LANGUAGE sql STABLE AS $$
 SELECT to_jsonb(g) || CASE WHEN g.one_time THEN jsonb_build_object('expires_at',NULL,'next_reset_at',NULL)
                            ELSE '{}'::jsonb END
                    || CASE WHEN g.metered_rate>0 THEN jsonb_build_object('quota_bytes',NULL)
                            ELSE '{}'::jsonb END
$$;

CREATE FUNCTION metered_wallet_access() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE g grants;
BEGIN
 IF NEW.balance_cents=0 THEN
  -- Fence all issued grant IDs so a delayed packet cannot charge a later top-up.
  UPDATE grants SET metered_paused=true
   WHERE user_id=NEW.id AND metered_rate>0 AND NOT metered_paused;
 ELSIF NEW.balance_cents>OLD.balance_cents THEN
  SELECT * INTO g FROM grants WHERE user_id=NEW.id AND enabled AND metered_paused
   AND NEW.balance_cents>=metered_min FOR UPDATE;
  IF FOUND THEN
   UPDATE grants SET enabled=false WHERE id=g.id;
   INSERT INTO grants(user_id,plan_id,plan_name,one_time,expires_at,reset_index,next_reset_at,
                      quota_bytes,upload,download,metered_rate,metered_min)
   VALUES(g.user_id,g.plan_id,g.plan_name,true,g.expires_at,0,g.next_reset_at,
          g.quota_bytes,g.upload,g.download,g.metered_rate,g.metered_min);
  END IF;
 END IF;
 RETURN NULL;
END $$;
CREATE TRIGGER metered_wallet_access AFTER UPDATE OF balance_cents ON users FOR EACH ROW
 WHEN (OLD.balance_cents IS DISTINCT FROM NEW.balance_cents)
 EXECUTE FUNCTION metered_wallet_access();

CREATE FUNCTION metered_access_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 PERFORM bump_agent_config('plan',NEW.plan_id);
 PERFORM private_doh_enqueue(NEW.user_id);
 RETURN NULL;
END $$;
CREATE TRIGGER metered_access_changed AFTER UPDATE OF metered_paused ON grants FOR EACH ROW
 WHEN (NEW.enabled AND OLD.metered_paused IS DISTINCT FROM NEW.metered_paused)
 EXECUTE FUNCTION metered_access_changed();

-- Called only for fresh node-counter deltas while holding the billing lock.
CREATE FUNCTION settle_metered_traffic(gid bigint, billed_bytes numeric) RETURNS void LANGUAGE plpgsql AS $$
DECLARE g grants; wallet users; amount numeric; debit bigint; carry bigint;
BEGIN
 SELECT * INTO STRICT g FROM grants WHERE id=gid;
 IF g.metered_rate=0 OR g.metered_paused OR billed_bytes<=0 THEN RETURN; END IF;
 SELECT * INTO STRICT wallet FROM users WHERE id=g.user_id FOR UPDATE;
 amount := wallet.metered_remainder + billed_bytes*g.metered_rate;
 debit := least(wallet.balance_cents,div(amount,1073741824))::bigint;
 carry := CASE WHEN debit=wallet.balance_cents THEN 0 ELSE mod(amount,1073741824)::bigint END;
 UPDATE users SET metered_remainder=carry,balance_cents=balance_cents-debit,
                  edit_version=edit_version+CASE WHEN debit>0 THEN 1 ELSE 0 END WHERE id=g.user_id;
 IF debit>0 THEN
  INSERT INTO balance_ledger(user_id,delta_cents,balance_after,kind,metered_grant_id)
   VALUES(g.user_id,-debit,wallet.balance_cents-debit,'metered_usage',gid);
 END IF;
END $$;

-- Both device APIs also enforce the same traffic entitlement as subscriptions.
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
 AND g.expires_at>clock_timestamp() AND grant_has_traffic(g)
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
        SELECT d.*,g.user_id,COALESCE(u.device_limit,p.device_limit) AS lim FROM input d JOIN LATERAL (SELECT * FROM grants WHERE id=d.grant_id OFFSET 0) g ON true JOIN users u ON u.id=g.user_id JOIN plans p ON p.id=g.plan_id WHERE g.enabled AND u.enabled AND NOT u.subscription_frozen AND p.enabled AND g.expires_at>clock_timestamp() AND grant_has_traffic(g) AND EXISTS(SELECT 1 FROM nodes n JOIN node_plans np ON np.node_id=n.id JOIN servers srv ON srv.id=n.server_id WHERE n.server_id=p_server AND srv.enabled AND srv.token_hash=p_token AND NOT srv.deleted AND n.enabled AND NOT n.deleted AND np.plan_id=p.id AND (d.node_id=0 OR n.id=d.node_id)) AND g.user_id=ANY(locked_users)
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
