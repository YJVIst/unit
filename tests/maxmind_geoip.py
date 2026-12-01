#!/usr/bin/env python3
"""Targeted real HTTP/PostgreSQL MaxMind integration. Test database only.
ASTRIVA_MAXMIND_CREDENTIALS points to a private JSON file, never a repo fixture.
"""
from pathlib import Path
source=Path(__file__).with_name('doh_monitor.py').read_text()
exec(compile(source[:source.index('\ntry:\n start();')],str(Path(__file__).with_name('doh_monitor.py')),'exec'))
endpoint='/admin/subscription-access/geoip/settings'
def settings():return a.call(endpoint)[0]
def provider(status=200,**kw):
 v=settings();body={k:v[k] for k in ['provider','account_id','version']};body['license_key']='';body.update(kw);return a.call(endpoint,'PUT',body,status)[0]
def download(status=200):
 sql("DELETE FROM rate_limits WHERE key LIKE 'geoip-update:%'")
 req=urllib.request.Request(origin+'/api/admin/subscription-access/geoip/download',data=b'{}',headers={'Content-Type':'application/json','Origin':origin,'X-Requested-With':'Astriva','X-CSRF-Token':a.csrf})
 try:r=a.op.open(req,timeout=190)
 except urllib.error.HTTPError as e:r=e
 raw=r.read();assert r.status==status,(r.status,raw[:200]);return json.loads(raw)
def fingerprint():return sql("SELECT md5(geo_data)||':'||version FROM subscription_access")
try:
 start();a=Client();a.login(email,secret);u=Client();pw='Geoip-fixture-password-2026';uid=u.call('/register','POST',{'email':'geoip@example.test','name':'geoip','password':pw},201)[0]['user']['id'];u.login('geoip@example.test',pw)
 for c,expected_status in [(Client(),401),(u,403)]:
  c.call(endpoint,status=expected_status);c.call(endpoint,'PUT',{'provider':'dbip','account_id':'','version':0},expected_status);c.call('/admin/subscription-access/geoip/download','POST',{},expected_status)
 a.call(endpoint,'PUT',{'provider':'dbip','account_id':'','version':0},403,{'X-CSRF-Token':'bad'})
 assert not settings()['has_key'];provider(400,provider='maxmind');provider(400,provider='https://127.0.0.1');provider(400,provider='maxmind',account_id="';DROP TABLE users;--",license_key='x'*20);provider(400,provider='maxmind',account_id='123',license_key='bad\r\nheader');provider(422,url='https://127.0.0.1')
 v=provider(provider='maxmind',account_id='123',license_key='fixture-license-key-123456');assert v['has_key'] and 'license_key' not in v
 assert sql('SELECT credential FROM geoip_provider_settings').startswith('v1:')
 provider(409,version=v['version']-1);provider(400,account_id='456');provider();assert settings()['has_key'];assert 'fixture-license-key' not in json.dumps(a.call('/admin/audit')[0])
 passed('admin/CSRF access, bounded credential validation, encrypted secret persistence, no key responses/audits, stale edits and account/key matching')
 # Existing Country database remains valid, including while replacement download fails.
 mmdb=Path(os.environ['ASTRIVA_TEST_MMDB']).read_bytes();sql("UPDATE subscription_access SET geo_data=decode('"+mmdb.hex()+"','hex'),geo_source='country-fixture',version=version+1")
 before=fingerprint();error=download(400);assert fingerprint()==before and 'fixture-license-key' not in json.dumps(error)
 passed('invalid MaxMind credential download preserves working Country database and policy version')
 credentials=Path(os.environ['ASTRIVA_MAXMIND_CREDENTIALS']);real=json.loads(credentials.read_text());provider(provider='maxmind',**real)
 if os.environ.get('ASTRIVA_MAXMIND_REUSE')=='1':
  sql("DELETE FROM rate_limits WHERE key LIKE 'geoip-update:%'")
  cached=Path(os.environ['ASTRIVA_MAXMIND_FIXTURE']).read_bytes()
  req=urllib.request.Request(origin+'/api/admin/subscription-access/geoip/upload',data=cached,headers={'Content-Type':'application/octet-stream','Origin':origin,'X-Requested-With':'Astriva','X-CSRF-Token':a.csrf})
  assert a.op.open(req,timeout=60).status==200
  sql("UPDATE subscription_access SET geo_source='MaxMind cached integration fixture'")
 else:download()
 v=settings();assert v['ready'] and v['bytes']>32*1024*1024 and v['source'].startswith('MaxMind') and v['build_epoch']>0
 data=bytes.fromhex(sql("SELECT encode(geo_data,'hex') FROM subscription_access"));dest=Path(os.environ.get('ASTRIVA_MAXMIND_FIXTURE',str(root/'city.mmdb')));dest.write_bytes(data);dest.chmod(0o600)
 assert real['license_key'] not in json.dumps(v) and real['license_key'] not in json.dumps(a.call('/admin/audit')[0])
 before=fingerprint();req=urllib.request.Request(origin+'/api/admin/subscription-access/geoip/upload',data=b'bad database',headers={'Content-Type':'application/octet-stream','Origin':origin,'X-Requested-With':'Astriva','X-CSRF-Token':a.csrf})
 sql("DELETE FROM rate_limits WHERE key LIKE 'geoip-update:%'")
 try:a.op.open(req);raise AssertionError('bad upload accepted')
 except urllib.error.HTTPError as e:assert e.code==400
 assert fingerprint()==before
 process.terminate();process.wait(timeout=10);start();assert settings()['has_key'] and settings()['source'].startswith('MaxMind')
 passed(('cached real City upload' if os.environ.get('ASTRIVA_MAXMIND_REUSE')=='1' else 'real authenticated City archive download')+', >32MiB database install, build metadata, invalid-upload rollback and restart persistence')
 # Exercise the City lookup in real DoH logs and saved alert evidence.
 toggle(True);save();fixture_ready()
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit,prices) VALUES(100,'DoH plan',30,1000000,10,'{}'); INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash,agent_version,core_version) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('"+hashlib.sha256(b'a'*64).hexdigest()+"','hex'),'0.10.4','1.14.4-yjunit.5')")
 a.call('/admin/nodes','POST',dict(name='DoH test',server_id=100,address='hk01.nodes.example.test',port=20443,sni='node.example.test',insecure=False,padding=[],cert_mode='self_signed',cert_domain='node.example.test',acme_email='',certificate='',private_key='',enabled=True,plan_ids=[100]));a.call('/admin/grants','POST',{'user_id':uid,'plan_id':100});zid=a.call('/admin/doh/zones','POST',{'name':'nodes.example.test','enabled':True})[0]['id'];a.call('/admin/doh/records','POST',{'zone_id':zid,'name':'hk01.nodes.example.test','record_type':'A','value':'203.0.113.9','ttl':60,'enabled':True})
 t=token(u);time.sleep(2)
 ips=['114.114.114.114','223.5.5.5','8.8.8.8','2001:4860:4860::8888','::ffff:223.5.5.5','192.0.2.1']
 for ip in ips:dns(t,ip=ip,ua='maxmind-fixture')
 wait_for(lambda:len(a.call('/admin/doh/logs?ua=maxmind-fixture')[0]['items'])==len(ips))
 rows=a.call('/admin/doh/logs?ua=maxmind-fixture')[0]['items'];by={r['client_ip']:r for r in rows}
 assert by['223.5.5.5']['location']==by['::ffff:223.5.5.5']['location'];assert by['223.5.5.5']['country']=='CN';assert by['8.8.8.8']['country']=='US';assert by['2001:4860:4860::8888']['country'];assert by['192.0.2.1']['country'] is None;assert any(r['location'] and r['location']['city'] for r in rows)
 rid=rule('City evidence',threshold=1);check();item=alert(rid,uid);e=a.call('/admin/doh/alerts/'+str(item['id'])+'/evidence')[0];assert all(r['location']==by[r['value']]['location'] for r in e['items'])
 for countries,deny,expected in [(['CN'],[],200),(['CN'],['CN'],403),(['US'],[],403)]:
  f=a.call('/admin/doh/firewall')[0];f['config'].update(enabled=True,country_allow=countries,country_deny=deny);a.call('/admin/doh/firewall','PUT',{'config':f['config'],'version':f['version']});dns(t,ip='223.5.5.5',expected=expected)
 f=a.call('/admin/doh/firewall')[0];f['config'].update(enabled=False,country_allow=[],country_deny=[]);a.call('/admin/doh/firewall','PUT',{'config':f['config'],'version':f['version']})
 p=a.call('/admin/subscription-access')[0];p['config']['country_allow']=['CN'];a.call('/admin/subscription-access','PUT',{'config':p['config'],'version':p['version']});assert a.call('/admin/subscription-access/preview','POST',{'ip':'223.5.5.5','ua':''})[0]['allowed'];assert not a.call('/admin/subscription-access/preview','POST',{'ip':'8.8.8.8','ua':''})[0]['allowed']
 (root/'geo-results.json').write_text(json.dumps({ip:by[ip]['location'] for ip in ips},ensure_ascii=False,indent=2))
 passed('IPv4/IPv6/mapped/unknown results, Chinese city fields, shared alert evidence, DoH country precedence and separate subscription policy')
 config=root/'maxmind-browser.json';config.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'output':str(root),'alert_id':item['id']}));config.chmod(0o600)
 if os.environ.get('ASTRIVA_DOH_BROWSER')=='1':subprocess.run(['node',str(Path(__file__).with_name('maxmind-browser.mjs')),str(config)],check=True)
 print('ALL',len(checks),'MAXMIND GROUPS PASSED');print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 upstream.shutdown();server.shutdown();server.server_close();log.close()
