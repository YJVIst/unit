#!/usr/bin/env python3
"""Real PostgreSQL, DNS wire, durable evidence and shared MMDB regression.
Requires the usual *_test DB env and ASTRIVA_TEST_MMDB pointing to a Country MMDB.
"""
from pathlib import Path
source=Path(__file__).with_name('doh_monitor.py').read_text()
exec(compile(source[:source.index('\ntry:\n start();')],str(Path(__file__).with_name('doh_monitor.py')),'exec'))
def fw():return a.call('/admin/doh/firewall')[0]
def firewall(status=200,**changes):
 v=fw();v['config'].update(changes);return a.call('/admin/doh/firewall','PUT',{'config':v['config'],'version':v['version']},status)[0]
def evidence(item,**kw):return a.call('/admin/doh/alerts/'+str(item['id'])+'/evidence?'+urllib.parse.urlencode(kw))[0]
try:
 start();a=Client();a.login(email,secret);u=Client();pw='Firewall-fixture-password-2026';uid=u.call('/register','POST',{'email':'firewall@example.test','name':'firewall','password':pw},201)[0]['user']['id'];u.login('firewall@example.test',pw)
 for path in ['/admin/doh/firewall','/admin/doh/alerts/1/evidence']:
  Client().call(path,status=401);u.call(path,status=403)
 v=fw();assert not v['config']['enabled'] and not v['geo']['ready']
 a.call('/admin/doh/firewall','PUT',{'config':v['config'],'version':v['version']},403,{'X-CSRF-Token':'wrong'})
 firewall(400,enabled=True,country_allow=['US']);firewall(400,empty_ua='wildcard');firewall(400,country_allow=["';DROP TABLE users;--"]);firewall(400,ua_deny=['x']*101);firewall(400,ua_deny=['bad\nheader'])
 firewall(enabled=False,country_allow=['us',' US ']);assert fw()['config']['country_allow']==['US'];a.call('/admin/doh/firewall','PUT',{'config':v['config'],'version':v['version']},409)
 firewall(country_allow=[])
 passed('default-off, admin/CSRF gates, validation, missing MMDB and stale-version conflicts')
 toggle(True);save();fixture_ready()
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit,prices) VALUES(100,'DoH plan',30,1000000,10,'{}'); INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash,agent_version,core_version) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('"+hashlib.sha256(b'a'*64).hexdigest()+"','hex'),'0.10.4','1.14.4-yjunit.5')")
 nid=a.call('/admin/nodes','POST',dict(name='DoH test',server_id=100,address='hk01.nodes.example.test',port=20443,sni='node.example.test',insecure=False,padding=[],cert_mode='self_signed',cert_domain='node.example.test',acme_email='',certificate='',private_key='',enabled=True,plan_ids=[100]))[0]['id']
 a.call('/admin/grants','POST',{'user_id':uid,'plan_id':100});zid=a.call('/admin/doh/zones','POST',{'name':'nodes.example.test','enabled':True})[0]['id'];a.call('/admin/doh/records','POST',{'zone_id':zid,'name':'hk01.nodes.example.test','record_type':'A','value':'203.0.113.9','ttl':60,'enabled':True})
 t=token(u);time.sleep(2.2)
 firewall(enabled=True,ua_allow=['Mihomo'],ua_deny=['curl'])
 dns(t,ua='MiHoMo/1.2');dns(t,ua='MIHOMO curl/8',expected=403);dns(t,ua='',expected=403)
 firewall(empty_ua='allow');dns(t,ua='');firewall(empty_ua='deny');dns(t,ua='',expected=403)
 firewall(ua_allow=[],ua_deny=['<script>'],empty_ua='rules');dns(t,ua='<script>alert(1)</script>',expected=403)
 firewall(enabled=False);dns(t,ua='<script>alert(1)</script>')
 wait_for(lambda:len(a.call('/admin/doh/logs?outcome=blocked')[0]['items'])>=4)
 rows=a.call('/admin/doh/logs?outcome=blocked')[0]['items'];assert all(x['user_id']==uid and x['blocked_by'] for x in rows);assert not a.call('/admin/doh/logs')[0]['geo_ready']
 passed('case-insensitive literal UA matching, blacklist priority, explicit empty UA policy, disabled bypass and merged blocked logs')
 mmdb=Path(os.environ['ASTRIVA_TEST_MMDB']).read_bytes();assert len(mmdb)<32*1024**2
 sql("UPDATE subscription_access SET geo_data=decode('"+mmdb.hex()+"','hex'),geo_source='test-country-fixture',geo_updated_at=now(),version=version+1")
 time.sleep(1.1);dns(t,ip='8.8.8.8',ua='geo-fixture');dns(t,ip='2001:4860:4860::8888',ua='geo-v6-fixture');dns(t,ip='::ffff:8.8.8.8',ua='geo-mapped-fixture')
 wait_for(lambda:len(a.call('/admin/doh/logs?ua=geo-')[0]['items'])==3)
 rows=a.call('/admin/doh/logs?ua=geo-')[0]['items'];assert all(x['country']=='US' for x in rows if x['client_ip']!='2001:4860:4860::8888') and next(x['country'] for x in rows if x['client_ip']=='2001:4860:4860::8888'),rows
 firewall(enabled=True,ua_allow=[],ua_deny=[],country_allow=['US'],empty_ua='allow')
 dns(t,ip='8.8.8.8',ua='');dns(t,ip='192.0.2.1',ua='',expected=403)
 firewall(country_deny=['US']);dns(t,ip='8.8.8.8',ua='',expected=403)
 firewall(country_allow=[],country_deny=[],deny_unknown_country=True);dns(t,ip='192.0.2.1',expected=403);dns(t,ip='8.8.8.8')
 # The panel ignores caller-provided geography, including Cloudflare-looking headers.
 firewall(country_deny=['US'],deny_unknown_country=False)
 before_upstream=len(public_state['names']);dns(t,ip='8.8.8.8',name='example.com',expected=403);assert len(public_state['names'])==before_upstream
 req=urllib.request.Request(origin+'/dns-query/'+t,data=wire(),headers={'Content-Type':'application/dns-message','User-Agent':'mihomo','X-Real-IP':'8.8.8.8','CF-IPCountry':'JP'})
 try:urllib.request.urlopen(req);raise AssertionError('Forged country accepted')
 except urllib.error.HTTPError as e:assert e.code==403
 # GET and POST share the exact same firewall, while management and domain proof stay usable.
 req=urllib.request.Request(origin+'/dns-query/'+t+'?dns='+base64.urlsafe_b64encode(wire()).decode().rstrip('='),headers={'X-Real-IP':'8.8.8.8','User-Agent':'mihomo'})
 try:urllib.request.urlopen(req);raise AssertionError('GET bypassed policy')
 except urllib.error.HTTPError as e:assert e.code==403
 assert json.load(urllib.request.urlopen(origin+'/dns-query/probe?nonce='+'a'*64))['proof'];assert a.call('/me')[0]['user']['role']=='admin'
 # Country database disappearance must fail closed, not disable active rules.
 sql('UPDATE subscription_access SET geo_data=NULL,version=version+1');time.sleep(1.1);dns(t,ip='8.8.8.8',expected=503)
 sql("UPDATE subscription_access SET geo_data=decode('"+mmdb.hex()+"','hex'),version=version+1");time.sleep(1.1)
 firewall(country_deny=[],deny_unknown_country=False,enabled=False)
 # Subscription access rules are separate from DoH rules even though they share the reader.
 sc=a.call('/admin/subscription-access')[0];sc['config']['ua_deny']=['fixture'];a.call('/admin/subscription-access','PUT',{'config':sc['config'],'version':sc['version']});dns(t,ua='fixture-client')
 passed('shared MMDB IPv4/IPv6/mapped results, country intersections, unknown handling, spoof protection, GET/POST parity and missing DB fail-closed')
 # Freeze the test data so a background checker cannot rotate our comparison window.
 sql('DELETE FROM doh_alert_rules;DELETE FROM doh_alerts;DELETE FROM doh_access_logs')
 generation=hashlib.sha256(t.encode()).hexdigest()
 sql("INSERT INTO doh_access_logs(bucket,key,user_id,user_name,email,generation,client_ip,client_net,user_agent,qname,qtype,outcome,hits,last_seen) SELECT date_trunc('minute',now()),sha256(convert_to('fixture'||i,'UTF8')),"+str(uid)+",'firewall','firewall@example.test',decode('"+generation+"','hex'),'203.0.113.'||i,'203.0.113.0/24',CASE WHEN i%2=0 THEN 'fixture-client' ELSE '<script>alert(1)</script>' END,'hk01.nodes.example.test','A','success',2,now() FROM generate_series(1,121) i")
 rid=rule('IP 完整证据',threshold=1);check();item=alert(rid,uid);assert item['value']>=121
 e=evidence(item,dimension='ip',limit=50);assert e['total']>=121 and e['has_more'];seen=[]
 for page in range(1,5):
  page_result=evidence(item,dimension='ip',limit=50,page=page,version=e['alert']['version']);seen+=page_result['items']
  if not page_result['has_more']:break
 assert len(seen)==e['total'] and len({x['value'] for x in seen})==len(seen)
 assert {f'203.0.113.{i}' for i in range(1,122)}.issubset({x['value'] for x in seen})
 assert e['alert']['value']==e['total'];assert sum(x['hits'] for x in seen)>=242
 assert evidence(item,dimension='ua')['total']>=2
 assert evidence(item,dimension='network')['total']>=1
 assert evidence(item,dimension='query')['items'][0]['outcome']=='success'
 assert evidence(item,search="';DROP TABLE users;--")['items']==[]
 a.call('/admin/doh/alerts/'+str(item['id'])+'/evidence?dimension=bad',status=400);a.call('/admin/doh/alerts/'+str(item['id'])+'/evidence?page=-1',status=400)
 a.call('/admin/doh/alerts/'+str(item['id'])+'/evidence?version=0',status=409);a.call('/admin/doh/alerts/999999/evidence',status=404)
 # New log IP and changed counts update snapshot and invalidate pagination version.
 dns(t,ip='8.8.8.8',ua='evidence-geo');wait_for(lambda:bool(a.call('/admin/doh/logs?ua=evidence-geo')[0]['items']));check()
 updated=alert(rid,uid);assert updated['version']>e['alert']['version'];a.call('/admin/doh/alerts/'+str(item['id'])+'/evidence?version='+str(e['alert']['version']),status=409)
 assert evidence(updated,search='8.8.8.8')['items'][0]['country']=='US'
 passed('durable merged evidence exposes all 121+ IPs without truncation, geo, counts, dimensions, pagination, literal filters and snapshot version protection')
 # Hold an evidence snapshot through automatic freezing, token invalidation and access-log purge.
 freeze=rule('冻结保留证据',action='freeze',threshold=1)
 sql("CREATE FUNCTION fixture_evidence_failure() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'fixture evidence storage failure'; END $$; CREATE TRIGGER fixture_evidence_failure BEFORE INSERT ON doh_alert_evidence FOR EACH STATEMENT EXECUTE FUNCTION fixture_evidence_failure()")
 sql("DELETE FROM rate_limits WHERE key LIKE 'doh-alert-check:%'");a.call('/admin/doh/alerts/check','POST',{},400)
 assert not a.call('/admin/users/'+str(uid))[0]['subscription_frozen'];assert sql('SELECT count(*) FROM doh_alerts WHERE rule_id='+str(freeze))=='0';assert evidence(updated)['total']>=121
 sql('DROP TRIGGER fixture_evidence_failure ON doh_alert_evidence;DROP FUNCTION fixture_evidence_failure()')
 check();frozen=alert(freeze,uid);assert frozen['state']=='handled'
 saved=evidence(frozen);assert saved['total']>=121;assert a.call('/admin/users/'+str(uid))[0]['subscription_frozen'];dns(t,expected=403)
 sql('DELETE FROM doh_access_logs');assert evidence(frozen)['total']==saved['total']
 # Historical alerts are explicitly identified as having no captured evidence.
 sql("INSERT INTO doh_alerts(rule_id,rule_name,kind,threshold,window_minutes,user_id,generation,value,state) VALUES(999,'历史告警','distinct_ips',1,10,"+str(uid)+",decode('"+generation+"','hex'),2,'resolved')")
 historical=json.loads(sql("SELECT row_to_json(a) FROM doh_alerts a WHERE rule_id=999"));assert evidence(historical)['alert']['evidence_at'] is None
 passed('failed evidence persistence rolls back alert/action; automatic freeze preserves snapshot through log cleanup; historical missing snapshots are explicit')
 # Keep non-mutating browser fixtures; screenshot UI with complete snapshot and saved firewall draft.
 sql('UPDATE doh_alert_rules SET enabled=false')
 config=root/'firewall-browser.json';config.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'output':str(root),'alert_id':frozen['id'],'open_alert_id':item['id'],'user_id':uid}));config.chmod(0o600)
 if os.environ.get('ASTRIVA_DOH_BROWSER')=='1':subprocess.run(['node',str(Path(__file__).with_name('doh-firewall-browser.mjs')),str(config)],check=True)
 print('ALL',len(checks),'DOH FIREWALL/EVIDENCE GROUPS PASSED');print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 upstream.shutdown();server.shutdown();server.server_close();log.close()
