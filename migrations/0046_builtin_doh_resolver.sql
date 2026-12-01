-- Preserve old encrypted integration data for rollback/export only. No external jobs remain.
ALTER TABLE builtin_doh_settings ADD COLUMN resolver_ready boolean NOT NULL DEFAULT false;
ALTER TABLE builtin_doh_settings ADD COLUMN all_plans boolean NOT NULL DEFAULT true;
ALTER TABLE builtin_doh_settings ADD COLUMN plan_ids bigint[] NOT NULL DEFAULT '{}';
ALTER TABLE builtin_doh_settings ADD COLUMN instance_id uuid NOT NULL DEFAULT gen_random_uuid();
ALTER TABLE builtin_doh_settings ADD COLUMN dns_address text NOT NULL DEFAULT '';
ALTER TABLE builtin_doh_settings ADD COLUMN dns_record_id text NOT NULL DEFAULT '';
ALTER TABLE builtin_doh_settings ADD COLUMN dns_zone_id text NOT NULL DEFAULT '';
ALTER TABLE builtin_doh_settings ADD COLUMN dns_name text NOT NULL DEFAULT '';
UPDATE builtin_doh_settings b SET all_plans=p.all_plans,plan_ids=p.plan_ids FROM private_doh_settings p;
UPDATE private_doh_settings SET enabled=false,version=version+1;
CREATE OR REPLACE FUNCTION private_doh_enqueue(uid bigint) RETURNS void LANGUAGE plpgsql AS $$
BEGIN RETURN; END $$;
CREATE TABLE builtin_doh_users (
 user_id bigint PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
 token_hash bytea NOT NULL UNIQUE, token text NOT NULL, credential_hash bytea NOT NULL,
 updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE builtin_doh_zones (
 id bigserial PRIMARY KEY, name text NOT NULL UNIQUE,
 enabled boolean NOT NULL DEFAULT true, version bigint NOT NULL DEFAULT 1
);
CREATE TABLE builtin_doh_records (
 id bigserial PRIMARY KEY, zone_id bigint NOT NULL REFERENCES builtin_doh_zones(id) ON DELETE CASCADE,
 name text NOT NULL, record_type text NOT NULL CHECK(record_type IN ('A','AAAA')),
 value text NOT NULL, ttl integer NOT NULL DEFAULT 60 CHECK(ttl BETWEEN 15 AND 300),
 enabled boolean NOT NULL DEFAULT true, version bigint NOT NULL DEFAULT 1,
 UNIQUE(zone_id,name,record_type,value)
);
CREATE INDEX builtin_doh_records_lookup ON builtin_doh_records(name);
-- The resolver checks node membership by normalized connection domain on every query.
CREATE INDEX builtin_doh_node_address ON nodes(lower(rtrim(address,'.')));
-- Retain trigger names/schema compatibility without scanning users for retired remote jobs.
CREATE OR REPLACE FUNCTION private_doh_user_event() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN RETURN NULL; END $$;
CREATE OR REPLACE FUNCTION private_doh_plan_event() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN RETURN NULL; END $$;
CREATE OR REPLACE FUNCTION private_doh_nodes_event() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN RETURN NULL; END $$;
