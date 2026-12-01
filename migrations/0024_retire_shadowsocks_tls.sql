-- Keep migration 23 immutable for installed databases. Retire only the SS
-- transport extension; AnyTLS certificates, credentials and accounting remain.
UPDATE nodes
SET cert_mode='none', sni='', insecure=false, padding='[]'::jsonb,
    cert_domain='', acme_email='', certificate='', private_key='', cert_sha256='',
    updated_at=now()
WHERE protocol='shadowsocks' AND cert_mode<>'none';

ALTER TABLE nodes DROP CONSTRAINT nodes_protocol_options;
ALTER TABLE nodes ADD CONSTRAINT nodes_protocol_options CHECK (
 (protocol='anytls' AND cert_mode<>'none' AND ss_method='' AND ss_obfs='none' AND ss_host='' AND ss_server_key='') OR
 (protocol='shadowsocks' AND cert_mode='none' AND ss_method IN ('2022-blake3-aes-128-gcm','2022-blake3-aes-256-gcm','2022-blake3-chacha20-poly1305') AND ss_server_key<>'' AND ((ss_obfs='none' AND ss_host='') OR (ss_obfs='http' AND ss_host<>'')))
);
