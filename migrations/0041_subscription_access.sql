CREATE TABLE subscription_access (
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
 config jsonb NOT NULL DEFAULT '{}', version bigint NOT NULL DEFAULT 0,
 geo_data bytea, geo_updated_at timestamptz, geo_source text NOT NULL DEFAULT ''
);
INSERT INTO subscription_access DEFAULT VALUES;
