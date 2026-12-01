#!/usr/bin/env python3
"""Upgrade schema 27 to 28 in an isolated *_test database, preserving old jobs."""
import pathlib,sys
new_binary=str(pathlib.Path(sys.argv[1]).resolve())
sys.argv[1]=sys.argv[2]
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
assert sql('SELECT max(version) FROM _sqlx_migrations')=='27'
try:
 sql("""
 INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash)
 VALUES(101,'Existing node','192.0.2.1',22,'fixture',decode(md5('upgrade-fixture'),'hex'));
 INSERT INTO server_updates(id,server_id,version,state,actor_id,message)
 VALUES('00000000-0000-0000-0000-000000000001',101,'v0.10.4','pending',1,'pending before upgrade'),
 ('00000000-0000-0000-0000-000000000002',101,'v0.10.3','succeeded',1,'completed before upgrade');
 """)
 before=sql("SELECT json_build_object('users',(SELECT jsonb_agg(to_jsonb(u)) FROM users u),'jobs',(SELECT jsonb_agg(to_jsonb(j) ORDER BY id) FROM server_updates j))")
 binary=new_binary;start()
 assert sql('SELECT max(version) FROM _sqlx_migrations')=='28'
 after=sql("SELECT json_build_object('users',(SELECT jsonb_agg(to_jsonb(u)) FROM users u),'jobs',(SELECT jsonb_agg(to_jsonb(j)-'batch_id' ORDER BY id) FROM server_updates j))")
 assert before==after
 assert sql('SELECT count(*) FROM server_updates WHERE batch_id IS NULL')=='2'
 assert sql('SELECT count(*) FROM server_update_batches')=='0'
 a=Client();a.login(email,secret)
 assert len(a.call('/admin/servers/101/update')[0]['items'])==2
 assert a.call('/admin/server-updates/batch')[0]['batch'] is None
 process.terminate();process.wait(timeout=10);start()
 assert sql('SELECT count(*) FROM server_updates')=='2'
 print('PASS schema 27 -> 28 preserves existing accounts, pending and completed node jobs; old job history and restart remain compatible',flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
