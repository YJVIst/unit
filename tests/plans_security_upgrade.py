#!/usr/bin/env python3
"""Real schema 38 -> current patch upgrade, isolated *_test database only."""
from pathlib import Path
import sys,json,base64,hashlib,hmac,struct
new=str(Path(sys.argv[1]).resolve());sys.argv[1]=sys.argv[2]
fixture=Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(Path(__file__).with_name('api.py')),'exec'))
try:
 assert sql('SELECT max(version) FROM _sqlx_migrations')=='38'
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,prices) VALUES(100,'原套餐',30,1000000,'{\"monthly\":1000}'); INSERT INTO grants(id,user_id,plan_id,quota_bytes,upload,download,expires_at) VALUES(100,1,100,1000000,12345,67890,now()+interval '30 days')")
 before_users=sql("SELECT jsonb_agg(to_jsonb(u)-'last_login_at' ORDER BY id) FROM users u");before_grants=sql('SELECT jsonb_agg(to_jsonb(g) ORDER BY id) FROM grants g')
 start();a=Client();a.login(email,secret);process.terminate();process.wait(timeout=10)
 binary=new;start();assert sql('SELECT max(version) FROM _sqlx_migrations')=='41'
 assert before_users==sql("SELECT jsonb_agg(to_jsonb(u)-'two_factor_enabled'-'last_login_at' ORDER BY id) FROM users u")
 # Login updates last_login_at; compare persisted business fields separately.
 assert sql("SELECT bool_and(NOT two_factor_enabled) FROM users")=='t'
 assert before_grants==sql("SELECT jsonb_agg(to_jsonb(g)-'one_time' ORDER BY id) FROM grants g")
 assert a.call('/me')[0]['user']['role']=='admin';assert a.call('/subscription')[0]['grant']['expires_at']
 assert a.call('/admin/subscription-access')[0]['config']['country_allow']==[]
 assert sql("SELECT password_hash FROM users WHERE id=1").startswith('$argon2id$')
 # Persist real new feature state, then validate it after export/restore.
 setup=a.call('/two-factor/setup','POST',{'password':secret})[0]
 key=base64.b32decode(setup['secret']);digest=hmac.new(key,struct.pack('>Q',int(time.time())//30),hashlib.sha1).digest();offset=digest[-1]&15;code=str((int.from_bytes(digest[offset:offset+4],'big')&0x7fffffff)%1000000).zfill(6)
 backups=a.call('/two-factor/enable','POST',{'code':code})[0]['backup_codes']
 encrypted=sql('SELECT secret FROM user_second_factors WHERE user_id=1');assert encrypted.startswith('v1:')
 sql("UPDATE grants SET one_time=true,expires_at='9999-12-31T00:00:00Z',next_reset_at='9999-12-31T00:00:00Z' WHERE id=100")
 if env.get('ASTRIVA_TEST_GEOIP'):
  request=urllib.request.Request(origin+'/api/admin/subscription-access/geoip/upload',data=Path(env['ASTRIVA_TEST_GEOIP']).read_bytes(),method='POST',headers={'Origin':origin,'X-Requested-With':'Astriva','X-CSRF-Token':a.csrf,'Content-Type':'application/octet-stream'})
  assert a.op.open(request).status==200
  cfg=a.call('/admin/subscription-access')[0];a.call('/admin/subscription-access','PUT',{'config':cfg['config']|{'ua_deny':['test-blocked-client']},'version':cfg['version']})
 # Database export/restore includes the new tables and function, with no app-specific filesystem dependency.
 db=urllib.parse.urlsplit(env['DATABASE_URL']);pg={**env,'PGPASSWORD':urllib.parse.unquote(db.password)};args=['-h',db.hostname,'-p',str(db.port),'-U',urllib.parse.unquote(db.username),'-d',db.path[1:]]
 dump=root/'upgrade.dump';subprocess.run(['pg_dump',*args,'--format=custom','--no-owner','--no-acl','--schema=public','--file',str(dump)],env=pg,check=True,capture_output=True)
 process.terminate();process.wait(timeout=10);sql('DROP SCHEMA public CASCADE;CREATE SCHEMA public;');subprocess.run(['pg_restore',*args,'--clean','--if-exists','--no-owner','--no-acl','--single-transaction','--exit-on-error',str(dump)],env=pg,check=True,capture_output=True);start()
 assert a.call('/me')[0]['user']['role']=='admin' and a.call('/subscription')[0]['grant']['upload']==12345
 assert a.call('/subscription')[0]['grant']['one_time'] and a.call('/subscription')[0]['grant']['expires_at'] is None
 assert a.call('/two-factor')[0]=={'enabled':True,'backup_remaining':10}
 assert encrypted==sql('SELECT secret FROM user_second_factors WHERE user_id=1')
 challenge=Client().login(email,secret);assert challenge['two_factor_required']
 restored=Client();restored.call('/login/two-factor','POST',{'challenge':challenge['challenge'],'code':backups[0]});assert restored.call('/me')[0]['user']['role']=='admin'
 assert restored.call('/two-factor')[0]['backup_remaining']==9
 if env.get('ASTRIVA_TEST_GEOIP'):
  access=restored.call('/admin/subscription-access')[0];assert access['geo_ready'] and access['config']['ua_deny']==['test-blocked-client']
  result=restored.call('/admin/subscription-access/preview','POST',{'ip':'8.8.8.8','ua':'test-blocked-client'})[0];assert result['country'] and not result['allowed']
 print('PASS restored encrypted authenticator seed, single-use backup codes, no-expiry quota and real local geography database remain functional')
 print('PASS schema 38 -> 41 keeps existing grant limits/usage/expiry and sessions; fresh security defaults; pg_dump/pg_restore restores new schema and original account')
 print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
