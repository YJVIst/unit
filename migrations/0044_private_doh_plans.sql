-- Existing deployments keep their all-plan behavior until an administrator selects plans.
ALTER TABLE private_doh_settings ADD COLUMN all_plans boolean NOT NULL DEFAULT true;
ALTER TABLE private_doh_settings ADD COLUMN plan_ids bigint[] NOT NULL DEFAULT '{}';
CREATE FUNCTION private_doh_applies(uid bigint) RETURNS boolean LANGUAGE sql STABLE AS $$
 SELECT enabled AND (all_plans OR EXISTS(
  SELECT 1 FROM grants g WHERE g.user_id=uid AND g.enabled AND g.plan_id=ANY(c.plan_ids)
 )) FROM private_doh_settings c
$$;
CREATE OR REPLACE FUNCTION private_doh_enqueue(uid bigint) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
 -- Existing mappings must always be queued, including users leaving the selected plans.
 IF private_doh_applies(uid) OR EXISTS(SELECT 1 FROM private_doh_users WHERE user_id=uid) THEN
  INSERT INTO private_doh_users(user_id) VALUES(uid)
  ON CONFLICT(user_id) DO UPDATE SET desired_version=private_doh_users.desired_version+1,
    next_attempt=now(),attempts=0,last_error='';
 END IF;
END $$;
