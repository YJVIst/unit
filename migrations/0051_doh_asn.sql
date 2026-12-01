ALTER TABLE subscription_access
 ADD COLUMN asn_data bytea,
 ADD COLUMN asn_updated_at timestamptz,
 ADD COLUMN asn_build_epoch bigint;
