#!/usr/bin/env python3
"""Upgrade schema 31 to 32 without changing existing users, billing or proxy nodes."""
import pathlib,sys
new=str(pathlib.Path(sys.argv[1]).resolve());sys.argv[1]=sys.argv[2]
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],'<isolated-upgrade-fixture>','exec'))
try:
 assert sql('SELECT max(version) FROM _sqlx_migrations')=='31'
 sql("INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode(repeat('00',32),'hex')); INSERT INTO plans(id,name,duration_days,traffic_bytes) VALUES(100,'fixture',30,1000000); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) VALUES(1000,100,'AnyTLS original','node.example.test',20443,'node.example.test','acme','node.example.test'); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain,protocol,ss_method,ss_server_key) VALUES(1001,100,'SS original','node.example.test',20444,'','none','','shadowsocks','2022-blake3-aes-128-gcm','encrypted-fixture'); INSERT INTO node_plans VALUES(1000,100),(1001,100)")
 before=sql("SELECT jsonb_agg(to_jsonb(n) ORDER BY id) FROM nodes n")
 users=sql("SELECT jsonb_agg(to_jsonb(u) ORDER BY id) FROM users u")
 binary=new;start()
 assert sql('SELECT max(version) FROM _sqlx_migrations')=='32'
 assert sql("SELECT jsonb_agg(to_jsonb(n)-'protocol_options' ORDER BY id) FROM nodes n")==before
 assert sql("SELECT jsonb_agg(to_jsonb(u) ORDER BY id) FROM users u")==users
 assert sql("SELECT bool_and(protocol_options='{}'::jsonb) FROM nodes")=='t'
 print('PASS schema 31 -> 32: existing AnyTLS/SS fields, keys, bindings and user credentials preserved',flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
