-- The existing upload/download counters already contain the accepted, weighted
-- bytes. Historical counters and the user's fractional-cent carry were billed
-- by the previous controller. Start the new checkpoint at that boundary.
ALTER TABLE grants
 ADD COLUMN metered_settled_bytes numeric(20,0) NOT NULL DEFAULT 0,
 ADD COLUMN metered_last_usage timestamptz;
UPDATE grants SET metered_settled_bytes=upload::numeric+download WHERE metered_rate>0;
ALTER TABLE balance_ledger ADD COLUMN metered_sources jsonb;

CREATE OR REPLACE FUNCTION grant_public(g grants) RETURNS jsonb LANGUAGE sql STABLE AS $$
 SELECT (to_jsonb(g)-'metered_settled_bytes'-'metered_last_usage')
        || CASE WHEN g.one_time THEN jsonb_build_object('expires_at',NULL,'next_reset_at',NULL)
                ELSE '{}'::jsonb END
        || CASE WHEN g.metered_rate>0 THEN jsonb_build_object('quota_bytes',NULL)
                ELSE '{}'::jsonb END
$$;

-- Resumed authorizations inherit the display counters from the fenced ID.
CREATE FUNCTION metered_initial_checkpoint() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 NEW.metered_settled_bytes := NEW.upload::numeric+NEW.download;
 RETURN NEW;
END $$;
CREATE TRIGGER metered_initial_checkpoint BEFORE INSERT ON grants FOR EACH ROW
 WHEN (NEW.metered_rate>0) EXECUTE FUNCTION metered_initial_checkpoint();

CREATE VIEW metered_unsettled_usage AS
 SELECT id,user_id,metered_rate,metered_last_usage,
        upload::numeric+download AS end_bytes,
        upload::numeric+download-metered_settled_bytes AS billed_bytes
 FROM grants WHERE metered_rate>0 AND NOT metered_paused
 AND upload::numeric+download>metered_settled_bytes;

CREATE FUNCTION metered_unsettled_units(uid bigint) RETURNS numeric LANGUAGE sql STABLE AS $$
 SELECT coalesce(sum(billed_bytes*metered_rate),0) FROM metered_unsettled_usage WHERE user_id=uid
$$;
CREATE FUNCTION available_balance(u users) RETURNS bigint LANGUAGE sql STABLE AS $$
 SELECT greatest(0,u.balance_cents-div(u.metered_remainder+metered_unsettled_units(u.id),1073741824))::bigint
$$;

-- Callers hold the existing billing transaction lock. Below the threshold this
-- path is read-only; even a FOR UPDATE wallet row lock is unnecessary here.
CREATE FUNCTION settle_metered_wallet(uid bigint, force_settlement boolean)
 RETURNS void LANGUAGE plpgsql AS $$
DECLARE
 units numeric := metered_unsettled_units(uid);
 balance bigint; debit bigint; carry bigint; source bigint; details jsonb;
BEGIN
 IF units=0 THEN RETURN; END IF;
 SELECT balance_cents,metered_remainder INTO STRICT balance,carry FROM users WHERE id=uid;
 units := units+carry;
 debit := least(balance,div(units,1073741824))::bigint;
 IF NOT force_settlement AND debit<100 AND debit<balance THEN RETURN; END IF;

 WITH advanced AS (
   UPDATE grants g SET metered_settled_bytes=s.end_bytes,metered_last_usage=NULL
   FROM metered_unsettled_usage s WHERE s.user_id=uid AND s.id=g.id
   RETURNING g.id,s.billed_bytes,s.metered_rate
 )
 SELECT CASE WHEN count(*)=1 THEN min(id) END,
        jsonb_agg(jsonb_build_object('grant_id',id,'bytes',billed_bytes,'rate',metered_rate) ORDER BY id)
 INTO source,details FROM advanced;
 UPDATE users SET balance_cents=balance-debit,
   metered_remainder=CASE WHEN debit=balance THEN 0 ELSE mod(units,1073741824)::bigint END,
   edit_version=edit_version+CASE WHEN debit>0 THEN 1 ELSE 0 END WHERE id=uid;
 IF debit>0 THEN
   INSERT INTO balance_ledger(user_id,delta_cents,balance_after,kind,metered_grant_id,metered_sources)
    VALUES(uid,-debit,balance-debit,'metered_usage',source,details);
 END IF;
END $$;
DROP FUNCTION settle_metered_traffic(bigint,numeric);
