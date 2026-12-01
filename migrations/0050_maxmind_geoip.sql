CREATE TABLE geoip_provider_settings (
    singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
    provider text NOT NULL DEFAULT 'dbip' CHECK(provider IN ('dbip','maxmind')),
    account_id text NOT NULL DEFAULT '',
    credential text NOT NULL DEFAULT '',
    version bigint NOT NULL DEFAULT 0
);
INSERT INTO geoip_provider_settings DEFAULT VALUES;
ALTER TABLE subscription_access ADD COLUMN geo_build_epoch bigint;
