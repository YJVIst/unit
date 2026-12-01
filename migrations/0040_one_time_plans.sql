-- Keep the existing finite timestamp wire format compatible with installed agents.
-- one_time is the business expiry flag; public APIs never expose the sentinel.
ALTER TABLE grants ADD COLUMN one_time boolean NOT NULL DEFAULT false;
ALTER TABLE grants ADD CONSTRAINT grants_one_time_expiry CHECK (
 NOT one_time OR expires_at='9999-12-31 00:00:00+00'::timestamptz
);
CREATE FUNCTION grant_public(g grants) RETURNS jsonb LANGUAGE sql STABLE AS $$
 SELECT to_jsonb(g) || CASE WHEN g.one_time
 THEN jsonb_build_object('expires_at',NULL,'next_reset_at',NULL)
 ELSE '{}'::jsonb END
$$;
