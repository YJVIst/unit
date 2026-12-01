ALTER TABLE nodes ADD COLUMN protocol TEXT NOT NULL DEFAULT 'anytls' CHECK(protocol IN ('anytls','shadowsocks'));
ALTER TABLE nodes ADD COLUMN ss_method TEXT NOT NULL DEFAULT '';
ALTER TABLE nodes ADD COLUMN ss_obfs TEXT NOT NULL DEFAULT 'none' CHECK(ss_obfs IN ('none','http'));
ALTER TABLE nodes ADD COLUMN ss_host TEXT NOT NULL DEFAULT '';
ALTER TABLE nodes ADD COLUMN ss_server_key TEXT NOT NULL DEFAULT '';
ALTER TABLE nodes DROP CONSTRAINT nodes_cert_mode_check;
ALTER TABLE nodes ADD CONSTRAINT nodes_cert_mode_check CHECK(cert_mode IN ('none','self_signed','acme','uploaded'));
ALTER TABLE nodes ADD CONSTRAINT nodes_protocol_options CHECK (
 (protocol='anytls' AND cert_mode<>'none' AND ss_method='' AND ss_obfs='none' AND ss_host='' AND ss_server_key='') OR
 (protocol='shadowsocks' AND cert_mode='none' AND ss_method IN ('2022-blake3-aes-128-gcm','2022-blake3-aes-256-gcm','2022-blake3-chacha20-poly1305') AND ss_server_key<>'' AND ((ss_obfs='none' AND ss_host='') OR (ss_obfs='http' AND ss_host<>'')))
);
