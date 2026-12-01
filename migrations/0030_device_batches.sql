-- One database call per device batch, using fresh snapshots after ordered locks.
-- Keep stale-lease cleanup outside this transaction to avoid cross-user lock cycles.
CREATE FUNCTION agent_refresh_devices(p_server bigint, p_devices jsonb)
RETURNS bigint[] LANGUAGE plpgsql VOLATILE AS $$
DECLARE
    locked_users bigint[];
    approved bigint[];
    uid bigint;
BEGIN
    SELECT array_agg(user_id ORDER BY user_id) INTO locked_users FROM (
        SELECT DISTINCT g.user_id FROM jsonb_to_recordset(p_devices) AS d(grant_id bigint)
        JOIN LATERAL (SELECT user_id FROM grants WHERE id=d.grant_id OFFSET 0) g ON true
    ) users_to_lock;
    IF locked_users IS NULL THEN RETURN ARRAY[]::bigint[]; END IF;
    FOREACH uid IN ARRAY locked_users LOOP
        PERFORM pg_advisory_xact_lock(-uid);
    END LOOP;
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
        SELECT DISTINCT p_server,e.user_id,e.ip::inet,true,statement_timestamp()
        FROM eligible e JOIN active a USING(user_id) WHERE e.lim=0 OR a.total<=e.lim
        ORDER BY e.user_id,e.ip::inet
        ON CONFLICT(server_id,user_id,ip) DO UPDATE SET admitted=true,last_seen=clock_timestamp()
        RETURNING user_id,ip
    ), accepted AS MATERIALIZED (
        SELECT e.* FROM eligible e JOIN renewed r ON r.user_id=e.user_id AND r.ip=e.ip::inet
    ), nodes AS (
        INSERT INTO node_online(node_id,user_id) SELECT DISTINCT node_id,user_id FROM accepted WHERE node_id>0 ORDER BY node_id,user_id
        ON CONFLICT(node_id,user_id) DO UPDATE SET last_seen=clock_timestamp() RETURNING node_id
    ) SELECT COALESCE(array_agg(i), ARRAY[]::bigint[]) INTO approved FROM accepted;
    RETURN approved;
END;
$$;
