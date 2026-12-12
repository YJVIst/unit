-- Prices, limits and posted charges are integer cents. Use the same day
-- boundary as daily_usage, including for delayed settlement of a quiet wallet.
CREATE TABLE metered_limits (
 user_id bigint PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
 daily_cents bigint NOT NULL CHECK (daily_cents BETWEEN 0 AND 100000000000),
 monthly_cents bigint NOT NULL CHECK (monthly_cents BETWEEN 0 AND 100000000000),
 alert_cents bigint NOT NULL CHECK (alert_cents BETWEEN 0 AND 100000000000),
 alert_day date,
 version bigint NOT NULL DEFAULT 1
);
ALTER TABLE grants ADD COLUMN metered_resume_on date, ADD COLUMN metered_limit text NOT NULL DEFAULT ''
 CHECK (metered_limit='' OR (metered_paused AND metered_limit IN ('daily','monthly')));
ALTER TABLE balance_ledger ADD COLUMN metered_day date;
CREATE INDEX metered_ledger_day ON balance_ledger
 (user_id, (coalesce(metered_day,(created_at AT TIME ZONE 'Asia/Hong_Kong')::date)))
 WHERE kind='metered_usage';
CREATE INDEX metered_paused_by_limit ON grants(metered_resume_on,user_id) WHERE enabled AND metered_limit<>'';

CREATE FUNCTION metered_today() RETURNS date LANGUAGE sql STABLE AS $$
 SELECT (statement_timestamp() AT TIME ZONE 'Asia/Hong_Kong')::date
$$;

CREATE FUNCTION metered_resume_date() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 NEW.metered_resume_on := CASE NEW.metered_limit
   WHEN 'daily' THEN metered_today()+1
   WHEN 'monthly' THEN (date_trunc('month',metered_today())+interval '1 month')::date END;
 RETURN NEW;
END $$;
-- On insert this runs after metered_initial_checkpoint (alphabetical trigger order).
CREATE TRIGGER metered_resume_date BEFORE INSERT OR UPDATE OF metered_limit ON grants
 FOR EACH ROW EXECUTE FUNCTION metered_resume_date();

CREATE FUNCTION metered_budget(uid bigint, period_day date)
 RETURNS TABLE(remaining bigint, reason text) LANGUAGE plpgsql AS $$
DECLARE
 limits metered_limits;
 day_left bigint; month_left bigint;
BEGIN
 SELECT * INTO limits FROM metered_limits WHERE user_id=uid;
 IF NOT FOUND OR (limits.daily_cents=0 AND limits.monthly_cents=0) THEN
   RETURN QUERY SELECT NULL::bigint,''::text;
   RETURN;
 END IF;
 SELECT nullif(limits.daily_cents,0)+coalesce(sum(delta_cents) FILTER (WHERE d=period_day),0),
        nullif(limits.monthly_cents,0)+coalesce(sum(delta_cents),0)
 INTO day_left,month_left
 FROM (SELECT delta_cents,coalesce(metered_day,(created_at AT TIME ZONE 'Asia/Hong_Kong')::date) d
       FROM balance_ledger WHERE user_id=uid AND kind='metered_usage') charged
 WHERE d>=date_trunc('month',period_day)::date AND d<=period_day;
 RETURN QUERY SELECT greatest(0,least(day_left,month_left)),
   CASE WHEN month_left IS NOT NULL AND (day_left IS NULL OR month_left<=day_left)
        THEN 'monthly' ELSE 'daily' END;
END $$;

-- Keep using the existing paused flag for every admission, device, DoH and
-- subscription check. Fence old grant IDs on each pause, including late reports.
CREATE FUNCTION refresh_metered_access(uid bigint) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
 g grants; balance bigint; budget record;
BEGIN
 SELECT * INTO g FROM grants WHERE user_id=uid AND enabled AND metered_rate>0 FOR UPDATE;
 IF NOT FOUND THEN RETURN; END IF;
 SELECT balance_cents INTO STRICT balance FROM users WHERE id=uid;
 IF balance=0 OR (g.metered_paused AND g.metered_limit='' AND balance<g.metered_min) THEN
   RETURN;
 END IF;
 SELECT * INTO budget FROM metered_budget(uid,metered_today());
 IF budget.remaining=0 THEN
   UPDATE grants SET metered_paused=true,
     metered_limit=CASE WHEN enabled THEN budget.reason ELSE '' END
   WHERE user_id=uid AND metered_rate>0 AND
     (NOT metered_paused OR (enabled AND metered_limit<>budget.reason));
 ELSIF g.metered_paused THEN
   UPDATE grants SET enabled=false WHERE id=g.id;
   INSERT INTO grants(user_id,plan_id,plan_name,one_time,expires_at,reset_index,next_reset_at,
                      quota_bytes,upload,download,metered_rate,metered_min)
   VALUES(g.user_id,g.plan_id,g.plan_name,true,g.expires_at,0,g.next_reset_at,
          g.quota_bytes,g.upload,g.download,g.metered_rate,g.metered_min);
 END IF;
END $$;

CREATE OR REPLACE FUNCTION metered_wallet_access() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NEW.balance_cents=0 THEN
   UPDATE grants SET metered_paused=true,metered_limit=''
   WHERE user_id=NEW.id AND metered_rate>0 AND (NOT metered_paused OR metered_limit<>'');
 ELSIF NEW.balance_cents>OLD.balance_cents AND EXISTS (
   SELECT 1 FROM grants WHERE user_id=NEW.id AND enabled AND metered_paused
 ) THEN
   PERFORM refresh_metered_access(NEW.id);
 END IF;
 RETURN NULL;
END $$;

CREATE OR REPLACE FUNCTION metered_initial_checkpoint() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE budget record;
BEGIN
 NEW.metered_settled_bytes := NEW.upload::numeric+NEW.download;
 SELECT * INTO budget FROM metered_budget(NEW.user_id,metered_today());
 IF budget.remaining=0 THEN
   NEW.metered_paused := true;
   NEW.metered_limit := budget.reason;
 END IF;
 RETURN NEW;
END $$;

CREATE OR REPLACE FUNCTION settle_metered_wallet(uid bigint, force_settlement boolean)
 RETURNS void LANGUAGE plpgsql AS $$
DECLARE
 units numeric; period_day date; budget record;
 balance bigint; debit bigint; carry bigint; source bigint; details jsonb;
BEGIN
 SELECT coalesce(sum(billed_bytes*metered_rate),0),
        coalesce((max(metered_last_usage) AT TIME ZONE 'Asia/Hong_Kong')::date,metered_today())
 INTO units,period_day FROM metered_unsettled_usage WHERE user_id=uid;
 IF units=0 THEN RETURN; END IF;
 SELECT balance_cents,metered_remainder INTO STRICT balance,carry FROM users WHERE id=uid;
 SELECT * INTO budget FROM metered_budget(uid,period_day);
 units := units+carry;
 debit := least(balance,budget.remaining,div(units,1073741824))::bigint;
 IF NOT force_settlement AND debit<100 AND debit<balance
    AND (budget.remaining IS NULL OR debit<budget.remaining) THEN RETURN; END IF;

 WITH advanced AS (
   UPDATE grants g SET metered_settled_bytes=s.end_bytes,metered_last_usage=NULL
   FROM metered_unsettled_usage s WHERE s.user_id=uid AND s.id=g.id
   RETURNING g.id,s.billed_bytes,s.metered_rate
 )
 SELECT CASE WHEN count(*)=1 THEN min(id) END,
        jsonb_agg(jsonb_build_object('grant_id',id,'bytes',billed_bytes,'rate',metered_rate) ORDER BY id)
 INTO source,details FROM advanced;
 UPDATE users SET balance_cents=balance-debit,
   metered_remainder=CASE WHEN debit=balance OR debit=budget.remaining THEN 0 ELSE mod(units,1073741824)::bigint END,
   edit_version=edit_version+CASE WHEN debit>0 THEN 1 ELSE 0 END WHERE id=uid;
 IF debit>0 THEN
   INSERT INTO balance_ledger(user_id,delta_cents,balance_after,kind,metered_grant_id,metered_sources,metered_day)
   VALUES(uid,-debit,balance-debit,'metered_usage',source,details,period_day);
 END IF;
 IF debit=budget.remaining AND debit<balance THEN
   UPDATE grants SET metered_paused=true,
     metered_limit=CASE WHEN enabled THEN budget.reason ELSE '' END
   WHERE user_id=uid AND metered_rate>0 AND NOT metered_paused;
 END IF;
END $$;

INSERT INTO mail_templates(kind,subject,body) VALUES
 ('metered_low','{{site}} · 按量套餐余额提醒','{{name}}，您的可用余额为 {{balance}}，已达到您设置的 {{threshold}} 提醒线。请及时充值，余额用尽后节点将暂停。');
