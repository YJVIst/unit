#!/usr/bin/env python3
"""Real schema 37 -> 38 upgrade; args NEW_BINARY OLD_0_13_1_BINARY, isolated *_test DB."""
from pathlib import Path
import sys, hashlib
new=str(Path(sys.argv[1]).resolve());sys.argv[1]=sys.argv[2]
fixture=Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(Path(__file__).with_name('api.py')),'exec'))
try:
 assert sql('SELECT max(version) FROM _sqlx_migrations')=='37'
 address='upgrade-registration@example.test';code='193847'
 hashed=hashlib.sha256((env['ASTRIVA_DATA_KEY'].lower()+':'+address+':'+code).encode()).hexdigest()
 sql(f"INSERT INTO email_codes(email,code_hash,expires_at) VALUES('{address}',decode('{hashed}','hex'),now()+interval '10 minutes'); UPDATE security_settings SET config=config||'{{\"email_verification\":true,\"smtp_host\":\"127.0.0.1\",\"smtp_port\":1,\"smtp_from\":\"sender@example.test\"}}'::jsonb")
 before=sql('SELECT jsonb_agg(to_jsonb(u) ORDER BY id) FROM users u')
 binary=new;start();assert sql('SELECT max(version) FROM _sqlx_migrations')=='38'
 assert before==sql('SELECT jsonb_agg(to_jsonb(u) ORDER BY id) FROM users u')
 assert sql(f"SELECT delivered AND encrypted_code='' AND delivery_attempts=0 AND code_hash=decode('{hashed}','hex') FROM email_codes WHERE email='{address}'")=='t'
 a=Client();a.login(email,secret)
 asset='/'+str(next((Path(__file__).resolve().parent.parent/'web/dist/admin-assets').glob('*.js')).relative_to(Path(__file__).resolve().parent.parent/'web/dist'))
 for client,status in [(Client(),401),(a,200)]:
  for method in ['GET','HEAD']:
   try:r=client.op.open(urllib.request.Request(origin+asset,method=method))
   except urllib.error.HTTPError as e:r=e
   assert r.status==status and r.headers['Cache-Control']=='no-store';r.read()
 for path in ['/assets/../'+asset.lstrip('/'),'/assets/%2e%2e/'+asset.lstrip('/'),'/../.env']:
  try:r=urllib.request.urlopen(origin+path)
  except urllib.error.HTTPError as e:r=e
  assert r.status==404;r.read()
 c=Client();c.call('/register','POST',{'email':address,'name':'Existing challenge','password':'Upgrade-password-2026','email_code':code},201)
 assert sql(f"SELECT count(*) FROM email_codes WHERE email='{address}'")=='0'
 process.terminate();process.wait(timeout=10);start();c.login(address,'Upgrade-password-2026');assert c.call('/me')[0]['user']['email']==address
 assert Client().call('/health')[0]=={'status':'ok'}
 import importlib.util
 spec=importlib.util.spec_from_file_location('maintenance',Path(__file__).resolve().parent.parent/'deploy/maintenance.py');maintenance=importlib.util.module_from_spec(spec);spec.loader.exec_module(maintenance)
 maintenance.CFG={'binary':binary,'health':origin+'/api/health'};maintenance.health(timeout=3)
 print('PASS real schema 37 -> 38 preserves accounts and old registration challenge; code consumed once; new account and sessions survive restart; maintenance health accepts reduced response')
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
