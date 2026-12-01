#!/usr/bin/env python3
"""Run schema 26 -> 27 against an isolated *_test database using the previous binary."""
import pathlib,sys,time,json
new_binary=str(pathlib.Path(sys.argv[1]).resolve())
sys.argv[1]=sys.argv[2]
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
assert sql('SELECT max(version) FROM _sqlx_migrations')=='26'
try:
 sql("""
 INSERT INTO plans(id,name,traffic_bytes,duration_days,enabled,listed,deleted) VALUES
 (101,'Hidden unused',1000,30,false,false,true),
 (102,'Hidden history',1000,30,false,false,true),
 (103,'Hidden still assigned',1000,30,false,false,true),
 (104,'Current',1000,30,true,true,false);
 INSERT INTO grants(user_id,plan_id,quota_bytes,expires_at,enabled) VALUES
 (1,102,1000,now()-interval '10 days',false),
 (1,103,1000,now()+interval '10 days',true);
 INSERT INTO orders(number,user_id,plan_id,plan_name,kind,cycle,amount_cents,status,quota_bytes,months,idempotency)
 VALUES('100001',1,102,'Original history name','new','monthly',1000,'paid',1000,1,'00000000-0000-0000-0000-000000000001');
 """)
 binary=new_binary;start()
 assert sql('SELECT max(version) FROM _sqlx_migrations')=='27'
 assert sql('SELECT count(*) FROM plans WHERE id IN(101,102)')=='0'
 assert sql('SELECT count(*) FROM plans WHERE id IN(103,104)')=='2'
 assert sql("SELECT plan_id IS NULL AND plan_name='Hidden history' FROM grants WHERE NOT enabled")=='t'
 assert sql("SELECT plan_id IS NULL AND plan_name='Original history name' FROM orders WHERE number='100001'")=='t'
 assert sql('SELECT plan_id FROM grants WHERE enabled')=='103'
 process.terminate();process.wait(timeout=10);start()
 assert sql('SELECT count(*) FROM plans')=='2'
 print('PASS schema 26 -> 27 removes unused and historical hidden plans, preserves order/grant snapshots, protects live references and restarts cleanly',flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
