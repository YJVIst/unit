-- Configuration-only foundation for the panel's own DoH service.
-- Existing external DNSDOH grants, workers and subscriptions remain unchanged.
CREATE TABLE builtin_doh_settings (
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
 enabled boolean NOT NULL DEFAULT false,
 provider text NOT NULL DEFAULT 'cloudflare' CHECK(provider='cloudflare'),
 credential text NOT NULL DEFAULT '',
 zone_id text NOT NULL DEFAULT '',
 zone_name text NOT NULL DEFAULT '',
 hostname text NOT NULL DEFAULT 'doh',
 proxied boolean NOT NULL DEFAULT false,
 version bigint NOT NULL DEFAULT 0,
 verified_at timestamptz,
 updated_at timestamptz NOT NULL DEFAULT now()
);
INSERT INTO builtin_doh_settings DEFAULT VALUES;
