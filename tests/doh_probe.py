#!/usr/bin/env python3
"""Opt-in DoH probe protection; isolated *_test PostgreSQL and loopback DNS only."""
from pathlib import Path
source=Path(__file__).with_name('doh_monitor.py').read_text()
exec(compile(source[:source.index('\ntry:\n start();')],str(Path(__file__).with_name('doh_monitor.py')),'exec'))
from collections import Counter

def fw():return a.call('/admin/doh/firewall')[0]
def firewall(**changes):
 v=fw();v['config'].update(changes);return a.call('/admin/doh/firewall','PUT',{'version':v['version'],'config':v['config']})[0]
def req(t,ip='203.0.113.5',method='POST',body=None,ctype='application/dns-message',ua='',query=None,extra=None):
 data=wire() if body is None else body
 path=origin+'/dns-query/'+t
 if method in ('GET','HEAD'):path+='?'+(query if query is not None else 'dns='+base64.urlsafe_b64encode(data).decode().rstrip('='));data=None
 headers={'X-Real-IP':ip,'User-Agent':ua,'Content-Type':ctype,**(extra or {})}
 try:res=urllib.request.urlopen(urllib.request.Request(path,method=method,data=data,headers=headers),timeout=10)
 except urllib.error.HTTPError as e:res=e
 return res.status,res.read(),res.headers

def expect(t,code,**kw):
 status,body,headers=req(t,**kw);assert status==code,(status,code,body[:140]);return headers

def reset(**changes):return firewall(enabled=True,probe_protection=True,**changes)

try:
 start();a=Client();a.login(email,secret);u=Client();pw='Probe-fixture-password-2026';uid=u.call('/register','POST',{'email':'probe@example.test','name':'probe','password':pw},201)[0]['user']['id'];u.login('probe@example.test',pw)
 assert fw()['config']['probe_protection']==False
 Client().call('/admin/doh/firewall',status=401);u.call('/admin/doh/firewall',status=403)
 v=fw();a.call('/admin/doh/firewall','PUT',{'version':v['version'],'config':{**v['config'],'probe_protection':True}},403,{'X-CSRF-Token':'bad'})
 a.call('/admin/doh/firewall','PUT',{'version':v['version'],'config':{**v['config'],'probe_protection':'true'}},422)
 toggle(True);save();fixture_ready()
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit,prices) VALUES(100,'DoH plan',30,1000000,10,'{}'); INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash,agent_version,core_version) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('"+hashlib.sha256(b'a'*64).hexdigest()+"','hex'),'0.10.4','1.14.4-yjunit.5')")
 a.call('/admin/nodes','POST',dict(name='DoH test',server_id=100,address='hk01.nodes.example.test',port=20443,sni='node.example.test',insecure=False,padding=[],cert_mode='self_signed',cert_domain='node.example.test',acme_email='',certificate='',private_key='',enabled=True,plan_ids=[100]));gid=a.call('/admin/grants','POST',{'user_id':uid,'plan_id':100})[0]['id'];zid=a.call('/admin/doh/zones','POST',{'name':'nodes.example.test','enabled':True})[0]['id'];a.call('/admin/doh/records','POST',{'zone_id':zid,'name':'hk01.nodes.example.test','record_type':'A','value':'203.0.113.9','ttl':60,'enabled':True})
 t=token(u);bad='0'*64;time.sleep(2)
 for _ in range(40):assert 'Retry-After' not in expect(bad,403)
 firewall(enabled=False,probe_protection=True)
 for _ in range(35):expect(bad,403)
 reset()
 for method in ['GET','POST']:expect(t,200,method=method,ua='');expect(t,200,method=method,ua='mihomo')
 assert json.load(urllib.request.urlopen(origin+'/dns-query/probe?nonce='+'b'*64))['proof']
 passed('default-off compatibility, admin/CSRF/type validation, master-switch dependency, standard GET/POST and empty UA; domain proof unaffected')

 reset()
 for _ in range(30):expect(bad,403)
 h=expect(bad,429);assert 1<=int(h['Retry-After'])<=60 and h['Cache-Control']=='no-store'
 expect(bad,429,method='GET');expect('%30'+bad[1:],429,method='GET');expect(bad,429,ip='::ffff:203.0.113.5')
 expect(bad,403,ip='203.0.113.6');expect(t,200)
 firewall(probe_protection=False);assert 'Retry-After' not in expect(bad,403)
 reset();expect(bad,403)
 passed('same-IP/key fixed cooldown and retry headers, GET/POST equivalence, percent-encoded/mapped-IP identity, different IP independence, healthy key behind same NAT and disable/re-enable clearing')

 # A fresh, confirmed missing token is served without repeating the blocked DB lookup.
 reset();expect(bad,403)
 lock_env={**env,'PGPASSWORD':urllib.parse.unquote(dsn.password),'PGAPPNAME':'astriva-probe-negative-lock'}
 lock=subprocess.Popen(['psql','-h',dsn.hostname,'-p',str(dsn.port or 5432),'-U',urllib.parse.unquote(dsn.username),'-d',dsn.path[1:],'-At','-v','ON_ERROR_STOP=1','-c',"BEGIN;SET LOCAL statement_timeout='4s';LOCK TABLE builtin_doh_users IN ACCESS EXCLUSIVE MODE;SELECT pg_sleep(2);COMMIT;"],env=lock_env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
 try:
  wait_for(lambda:sql("SELECT EXISTS(SELECT 1 FROM pg_locks l JOIN pg_stat_activity a ON a.pid=l.pid WHERE a.application_name='astriva-probe-negative-lock' AND l.mode='AccessExclusiveLock' AND l.granted)")=='t',3)
  at=time.monotonic();expect(bad,403);fast=time.monotonic()-at;assert fast<.5,fast
  at=time.monotonic();expect(t,200);live=time.monotonic()-at;assert live>.5,live
 finally:lock.communicate(timeout=6)
 assert lock.returncode==0
 passed('real database table lock confirms unknown-key negative caching while a valid key still checks live authorization')

 reset()
 for n in range(120):expect(hashlib.sha256(('rotating-'+str(n)).encode()).hexdigest(),403,ip='203.0.113.40')
 h=expect(hashlib.sha256(b'rotating-121').hexdigest(),429,ip='203.0.113.40');assert h['Retry-After']
 expect(t,200,ip='203.0.113.40')
 for _ in range(10):expect(t,200,ip='203.0.113.40',extra={'CF-IPCountry':'CN','X-ASN':'1'})
 passed('rotating unknown-key source limit with valid cold/live credentials still allowed from the same source')

 reset()
 for method,body,ctype,query,code in [('PUT',None,'application/dns-message',None,405),('HEAD',None,'application/dns-message',None,405),('POST',b'bad','application/dns-message',None,400),('POST',None,'application/json',None,415),('POST',b'x'*4097,'application/dns-message',None,413),('GET',None,'application/dns-message','dns=@@@',400),('GET',None,'application/dns-message','dns=abc&other=1',400)]:expect(t,code,method=method,body=body,ctype=ctype,query=query,ip='203.0.113.50')
 for _ in range(23):expect(t,415,ctype='application/json',ip='203.0.113.50')
 expect(t,429,ctype='application/json',ip='203.0.113.50');expect(t,200,ip='203.0.113.50')
 passed('method/content-type/body/query validation counts exactly once; malformed source cooldown never blocks well-formed authorized queries')

 for change,restore in [(f'UPDATE users SET enabled=false WHERE id={uid}',f'UPDATE users SET enabled=true WHERE id={uid}'),(f'UPDATE grants SET expires_at=now()-interval \'1 day\' WHERE id={gid}',f'UPDATE grants SET expires_at=now()+interval \'30 days\' WHERE id={gid}'),(f'UPDATE grants SET upload=quota_bytes WHERE id={gid}',f'UPDATE grants SET upload=0 WHERE id={gid}')]:
  reset();sql(change)
  for _ in range(30):expect(t,403,ip='203.0.113.60')
  expect(t,429,ip='203.0.113.60');sql(restore);expect(t,200,ip='203.0.113.60')
 reset();edit(uid,True)
 for _ in range(30):expect(t,403,ip='203.0.113.61')
 expect(t,429,ip='203.0.113.61');edit(uid,False);old=t;t=token(u);assert old!=t
 expect(t,200,ip='203.0.113.61')
 rid=rule('旧密钥不可冻结用户',action='freeze',kind='failures',threshold=1)
 for _ in range(35):assert req(old,ip='203.0.113.61')[0] in [403,429]
 wait_for(lambda:a.call('/admin/doh/logs')[0]['queued']==0);check();assert not a.call('/admin/users/'+str(uid))[0]['subscription_frozen'];assert not a.call('/admin/doh/alerts?rule_id='+str(rid))[0]['items']
 sql('UPDATE doh_alert_rules SET enabled=false')
 passed('known disabled/expired/exhausted credentials are never negative-cached; immediate recovery, freeze/unfreeze rotation, old-key retry cannot freeze the new credential')

 reset();u.call('/subscription/rotate','POST',{});old=t;t=token(u)
 for _ in range(35):assert req(old,ip='203.0.113.70')[0] in [403,429]
 expect(t,200,ip='203.0.113.70')
 reset();at=time.monotonic()
 with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:mixed=list(pool.map(lambda i:(i%5==0,req(t if i%5==0 else bad,ip='203.0.113.80')[0]),range(100)))
 results=[status for valid,status in mixed if not valid];healthy=[status for valid,status in mixed if valid]
 assert Counter(results)=={403:30,429:50},Counter(results)
 assert healthy==[200]*20,healthy
 durations=[]
 for _ in range(30):
  tick=time.monotonic();expect(t,200,ip='203.0.113.80');durations.append(time.monotonic()-tick)
 wait_for(lambda:{'probe_credential','probe_source','probe_malformed'}.issubset({x['blocked_by'] for x in a.call('/admin/doh/logs?outcome=rate_limited&limit=500')[0]['items']}))
 assert t not in json.dumps(a.call('/admin/doh/logs?limit=500')[0]) and t not in (root/'server.log').read_text()
 process.terminate();process.wait(timeout=10);start();assert fw()['config']['probe_protection'];expect(bad,403,ip='203.0.113.80');expect(t,200)
 (root/'probe-performance.json').write_text(json.dumps({'parallel_invalid_requests':80,'parallel_valid_requests':20,'parallel_valid_all_succeeded':True,'parallel_statuses':dict(Counter(results)),'valid_sequential_requests':30,'valid_median_ms':statistics.median(durations)*1000,'valid_max_ms':max(durations)*1000,'note':'Local isolated fixture; not a production throughput claim'},indent=2))
 passed('subscription reset, 80 invalid and 20 valid concurrent requests counted correctly, valid traffic survives abuse, visible reasons, no plaintext tokens and restart persistence with fresh counters')
 config=root/'probe-browser.json';config.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'output':str(root)}));config.chmod(0o600)
 if os.environ.get('ASTRIVA_DOH_BROWSER')=='1':subprocess.run(['node',str(Path(__file__).with_name('doh-probe-browser.mjs')),str(config)],check=True)
 print('ALL',len(checks),'DOH PROBE GROUPS PASSED');print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 upstream.shutdown();server.shutdown();server.server_close();log.close()
