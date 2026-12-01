-- Historical migrations and cryptographic namespaces remain immutable.
ALTER TABLE site_settings ALTER COLUMN site_name SET DEFAULT 'Astriva';
UPDATE site_settings SET site_name='Astriva',version=version+1 WHERE site_name='YJunit';
