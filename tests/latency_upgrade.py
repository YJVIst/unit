#!/usr/bin/env python3
"""Schema 35 -> 36 preserves user/usage data; explicit dev rollback is verified."""
import pathlib,sys,hashlib
new=str(pathlib.Path(sys.argv[1]).resolve());sys.argv[1]=sys.argv[2]
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
old=binary
try:
 assert sql('SELECT max(version) FROM _sqlx_migrations')=='35'
 sql("INSERT INTO users(id,email,name,password_hash) VALUES(2,'upgrade@example.test','fixture',(SELECT password_hash FROM users WHERE id=1)); INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit) VALUES(100,'fixture',30,1000000,1); INSERT INTO grants(id,user_id,plan_id,quota_bytes,upload,download,expires_at) VALUES(200,2,100,1000000,123,456,now()+interval '1 day');")
 token='a'*64
 sql(f"INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('{hashlib.sha256(token.encode()).hexdigest()}','hex')); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) VALUES(1000,100,'node','node.example.test',20443,'node.example.test','acme','node.example.test'); INSERT INTO node_plans VALUES(1000,100); INSERT INTO online_devices(server_id,user_id,ip,admitted) VALUES(100,2,'203.0.113.1',true);")
 def fingerprint():return sql("SELECT jsonb_build_object('users',(SELECT jsonb_agg(to_jsonb(u) ORDER BY id) FROM users u),'grants',(SELECT jsonb_agg(to_jsonb(g) ORDER BY id) FROM grants g),'devices',(SELECT jsonb_agg(to_jsonb(d)) FROM online_devices d))")
 before=fingerprint();binary=new;start()
 assert sql('SELECT max(version) FROM _sqlx_migrations')=='36'
 assert before==fingerprint()
 process.terminate();process.wait(timeout=10)
 sql('BEGIN; DROP FUNCTION agent_refresh_devices_v2(bigint,jsonb,boolean); DELETE FROM _sqlx_migrations WHERE version=36; COMMIT;')
 binary=old;start();assert before==fingerprint()
 assert Client().call('/agent/device-admit','POST',{'grant_id':200,'node_id':1000,'ip':'203.0.113.1'},headers={'Authorization':'Bearer '+token})[0]['allowed']
 passed('schema 35 -> 36 and explicit stopped-service rollback preserve users, quotas, counters and leases')
 print('Artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
