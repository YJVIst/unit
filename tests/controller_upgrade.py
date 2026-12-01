#!/usr/bin/env python3
"""Upgrade schema 29 to 31; use NEW_BINARY OLD_0_10_6_BINARY and an isolated *_test DB."""
import pathlib,sys,hashlib
new=str(pathlib.Path(sys.argv[1]).resolve());sys.argv[1]=sys.argv[2]
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
try:
 assert sql('SELECT max(version) FROM _sqlx_migrations')=='29'
 sql("INSERT INTO users(id,email,name,password_hash) VALUES(2,'upgrade@example.test','fixture',(SELECT password_hash FROM users WHERE id=1)); INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit) VALUES(100,'fixture',30,1000000,1); INSERT INTO grants(id,user_id,plan_id,quota_bytes,upload,download,expires_at) VALUES(200,2,100,1000000,123,456,now()+interval '1 day');")
 token='a'*64;sql(f"INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES(100,'server','192.0.2.1',22,'fixture',decode('{hashlib.sha256(token.encode()).hexdigest()}','hex')); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) VALUES(1000,100,'node','node.example.test',20443,'node.example.test','acme','node.example.test'); INSERT INTO node_plans VALUES(1000,100); INSERT INTO online_devices(server_id,user_id,ip,admitted) VALUES(100,2,'203.0.113.1',true); INSERT INTO node_online VALUES(1000,2,now());")
 before=sql("SELECT jsonb_build_object('users',(SELECT jsonb_agg(to_jsonb(u) ORDER BY id) FROM users u),'grants',(SELECT jsonb_agg(to_jsonb(g) ORDER BY id) FROM grants g),'devices',(SELECT jsonb_agg(to_jsonb(d)) FROM online_devices d))")
 binary=new;start()
 assert sql('SELECT max(version) FROM _sqlx_migrations')=='31'
 after=sql("SELECT jsonb_build_object('users',(SELECT jsonb_agg(to_jsonb(u) ORDER BY id) FROM users u),'grants',(SELECT jsonb_agg(to_jsonb(g) ORDER BY id) FROM grants g),'devices',(SELECT jsonb_agg(to_jsonb(d)) FROM online_devices d))")
 assert before==after
 assert sql("SELECT agent_refresh_devices(100,'[{\"i\":0,\"grant_id\":200,\"node_id\":1000,\"ip\":\"203.0.113.1\"}]'::jsonb)")=='{0}'
 assert sql("SELECT to_regclass('online_server_recent') IS NULL AND to_regclass('node_online_recent') IS NULL")=='t'
 assert sql("SELECT indexdef FROM pg_indexes WHERE indexname='online_user'").endswith('USING btree (user_id)')
 assert sql("SELECT agent_device_admit(100,1000,200,'203.0.113.1'::inet)")=='t'
 assert sql("SELECT agent_device_admit(100,1000,200,'203.0.113.2'::inet)")=='f'
 sql('UPDATE grants SET quota_bytes=upload+download WHERE id=200')
 assert int(sql("SELECT revision FROM agent_config_versions WHERE scope='plan' AND id=100"))>=1
 assert sql("SELECT agent_device_admit(100,1000,200,'203.0.113.1'::inet)")=='f'
 process.terminate();process.wait(timeout=10);start()
 assert sql('SELECT upload||\',\'||download FROM grants WHERE id=200')=='123,456'
 print('PASS schema 29 -> 31 preserves users, grants, usage and live device rows; indexed lookup, global cap, durable invalidation and exhaustion remain correct after restart',flush=True)
 print('Upgrade artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
