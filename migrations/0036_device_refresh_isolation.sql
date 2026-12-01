-- Nonblocking small batches never hold one user lock while waiting for another.
-- Deferred users retry in independent single-user transactions. Old function is
-- retained for compatibility; reverting the binary also requires an explicit
-- migration rollback because SQLx validates its embedded migration inventory.
CREATE FUNCTION agent_refresh_devices_v2(p_server bigint, p_devices jsonb, p_wait boolean DEFAULT false)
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
        SELECT d.*,g.user_id,COALESCE(u.device_limit,p.device_limit) AS lim FROM input d JOIN LATERAL (SELECT * FROM grants WHERE id=d.grant_id OFFSET 0) g ON true JOIN users u ON u.id=g.user_id JOIN plans p ON p.id=g.plan_id WHERE g.enabled AND u.enabled AND p.enabled AND g.expires_at>clock_timestamp() AND g.upload+g.download<g.quota_bytes AND EXISTS(SELECT 1 FROM nodes n JOIN node_plans np ON np.node_id=n.id JOIN servers srv ON srv.id=n.server_id WHERE n.server_id=p_server AND srv.enabled AND NOT srv.deleted AND n.enabled AND NOT n.deleted AND np.plan_id=p.id AND (d.node_id=0 OR n.id=d.node_id)) AND g.user_id=ANY(locked_users)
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
        IF agent_device_admit(p_server,item.node_id,item.grant_id,item.ip::inet) THEN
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
