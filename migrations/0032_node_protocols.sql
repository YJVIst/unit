ALTER TABLE nodes ADD COLUMN protocol_options JSONB NOT NULL DEFAULT '{}'::jsonb CHECK(jsonb_typeof(protocol_options)='object');
ALTER TABLE nodes DROP CONSTRAINT nodes_protocol_check;
ALTER TABLE nodes ADD CONSTRAINT nodes_protocol_check CHECK(protocol IN ('anytls','shadowsocks','vmess','vless','trojan','hysteria','hysteria2','tuic','naive','socks','http','mixed','snell','shadowtls'));
ALTER TABLE nodes DROP CONSTRAINT nodes_cert_mode_check;
ALTER TABLE nodes ADD CONSTRAINT nodes_cert_mode_check CHECK(cert_mode IN ('none','self_signed','acme','uploaded','reality'));
ALTER TABLE nodes DROP CONSTRAINT nodes_protocol_options;
ALTER TABLE nodes ADD CONSTRAINT nodes_protocol_options CHECK (
 (protocol='anytls' AND cert_mode IN ('self_signed','acme','uploaded') AND ss_method='' AND ss_obfs='none' AND ss_host='' AND ss_server_key='' AND protocol_options='{}'::jsonb) OR
 (protocol='shadowsocks' AND cert_mode='none' AND ss_method IN ('2022-blake3-aes-128-gcm','2022-blake3-aes-256-gcm','2022-blake3-chacha20-poly1305') AND ss_server_key<>'' AND ((ss_obfs='none' AND ss_host='') OR (ss_obfs='http' AND ss_host<>'')) AND protocol_options='{}'::jsonb) OR
 (protocol NOT IN ('anytls','shadowsocks') AND ss_method='' AND ss_obfs='none' AND ss_host='' AND ss_server_key=''
  AND (cert_mode<>'reality' OR protocol IN ('vless','trojan'))
  AND (protocol NOT IN ('hysteria','hysteria2','tuic','naive') OR cert_mode IN ('self_signed','acme','uploaded'))
  AND (protocol NOT IN ('socks','snell','shadowtls') OR cert_mode='none'))
);
