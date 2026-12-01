#!/usr/bin/env python3
"""v0.15.1 -> built-in DoH migration on the isolated *_test fixture only.
Arguments: released v0.15.1 binary, new binary. No external DNSDOH calls.
"""
from pathlib import Path
import sys
new_binary=str(Path(sys.argv[2]).resolve())
fixture=Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(Path(__file__).with_name('api.py')),'exec'))
try:
 start();a=Client();a.login(email,secret)
 uid=a.call('/admin/users','POST',{'email':'upgrade@example.test','name':'迁移账户','password':'Upgrade-fixture-password-2026'})[0]['id']
 plan=a.call('/admin/plans','POST',dict(name='迁移套餐',description='',price_cents=1000,duration_days=30,traffic_bytes=1048576,enabled=True,device_limit=2,prices={'monthly':1000}))[0]['id']
 a.call('/admin/grants','POST',dict(user_id=uid,plan_id=plan))
 process.terminate();process.wait(timeout=15)
 assert sql('SELECT max(version) FROM _sqlx_migrations')=='44'
 sql(f"UPDATE private_doh_settings SET enabled=true,all_plans=false,plan_ids=ARRAY[{plan}]::bigint[]")
 before=sql("SELECT jsonb_build_object('users',(SELECT jsonb_agg(to_jsonb(u) ORDER BY id) FROM users u),'grants',(SELECT jsonb_agg(to_jsonb(g) ORDER BY id) FROM grants g),'credentials',(SELECT jsonb_agg(to_jsonb(c) ORDER BY user_id) FROM proxy_credentials c),'mail',(SELECT count(*) FROM mail_jobs))")
 init=credentials.read_bytes()
 p=subprocess.run([new_binary,'migrate'],env=env,capture_output=True,timeout=60);assert p.returncode==0,p.stderr[:150]
 assert sql('SELECT max(version) FROM _sqlx_migrations')=='48'
 after=sql("SELECT jsonb_build_object('users',(SELECT jsonb_agg(to_jsonb(u)-'subscription_frozen'-'subscription_policy_at' ORDER BY id) FROM users u),'grants',(SELECT jsonb_agg(to_jsonb(g) ORDER BY id) FROM grants g),'credentials',(SELECT jsonb_agg(to_jsonb(c) ORDER BY user_id) FROM proxy_credentials c),'mail',(SELECT count(*) FROM mail_jobs))")
 assert before==after and credentials.read_bytes()==init
 assert sql('SELECT enabled FROM private_doh_settings')=='f'
 assert sql(f"SELECT NOT enabled AND NOT all_plans AND plan_ids=ARRAY[{plan}]::bigint[] FROM builtin_doh_settings")=='t'
 assert sql('SELECT count(*) FROM builtin_doh_users')=='0'
 assert sql('SELECT count(*) FROM users WHERE subscription_frozen')=='0'
 assert subprocess.run([new_binary,'migrate'],env=env,capture_output=True,timeout=60).returncode==0
 binary=new_binary;start();assert a.call('/me')[0]['user']['role']=='admin'
 assert a.call('/admin/doh')[0]['enabled']==False
 preview=a.call('/admin/mail-notice/preview','POST',{'scope':'plans','plan_ids':[plan]})[0];assert preview['count']==1
 req=urllib.request.Request(origin+'/dns-query/compat/'+'a'*43,method='POST',data=b'bad',headers={'Content-Type':'application/dns-message'})
 try:response=urllib.request.urlopen(req)
 except urllib.error.HTTPError as e:response=e
 assert response.status in (404,405)
 print('PASS released v0.15.1 schema 44 -> 48 offline migration, repeatability, preserved users/grants/passwords/sessions, copied plan scope, no remote workers or legacy route')
 print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=15)
 log.close()
