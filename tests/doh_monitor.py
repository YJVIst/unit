#!/usr/bin/env python3
"""Real isolated PostgreSQL + DNS wire integration for DoH logging, alerts and freeze."""
from pathlib import Path
src=Path(__file__).with_name('doh_resolver.py').read_text()
exec(compile(src[:src.index('\ntry:\n start();')],str(Path(__file__).with_name('doh_resolver.py')),'exec'))
env['ASTRIVA_TRUST_PROXY']='true'
def wait_for(fn,seconds=12):
 end=time.monotonic()+seconds
 while time.monotonic()<end:
  if fn():return
  time.sleep(.2)
 raise AssertionError('Timed out waiting for observable state')
def dns(t,ip='203.0.113.5',ua='fixture-client',name='hk01.nodes.example.test',expected=200):
 req=urllib.request.Request(origin+'/dns-query/'+t,method='POST',data=wire(name),headers={'Content-Type':'application/dns-message','User-Agent':ua,'X-Real-IP':ip})
 try:r=urllib.request.urlopen(req,timeout=10)
 except urllib.error.HTTPError as e:r=e
 body=r.read();assert r.status==expected,(r.status,body[:100]);return body
def edit(uid,frozen,enabled=True):
 u=a.call('/admin/users/'+str(uid))[0];g=u['grant'];body=dict(name=u['name'],email=u['email'],password='',inviter_email=u.get('inviter_email') or '',commission_bps=u.get('commission_bps'),balance_cents=u['balance_cents'],enabled=enabled,role=u['role'],device_limit=u.get('device_limit'),plan_id=g['plan_id'] if g else None,quota_bytes=g['quota_bytes'] if g else None,used_bytes=None,expires_at=g['expires_at'] if g else None,one_time=bool(g and g.get('one_time')),version=u['edit_version'],subscription_frozen=frozen)
 return a.call('/admin/users/'+str(uid),'PUT',body)
def check():
 sql("DELETE FROM rate_limits WHERE key LIKE 'doh-alert-check:%'");return a.call('/admin/doh/alerts/check','POST',{})
def rule(name,action='alert',kind='distinct_ips',threshold=1):
 return a.call('/admin/doh/rules','POST',dict(name=name,kind=kind,window_minutes=10,threshold=threshold,action=action,enabled=True))[0]['id']
def alert(rid,uid):
 rows=a.call('/admin/doh/alerts?rule_id='+str(rid))[0]['items'];return next(x for x in rows if x['user_id']==uid)
def sub(url,expected=200):
 try:r=urllib.request.urlopen(url+'?format=base64',timeout=10)
 except urllib.error.HTTPError as e:r=e
 b=r.read();assert r.status==expected,(r.status,b[:100]);return b
try:
 start();a=Client();a.login(email,secret);u=Client();pw='Monitor-fixture-password-2026';uid=u.call('/register','POST',{'email':'monitor@example.test','name':'monitor','password':pw},201)[0]['user']['id'];u.login('monitor@example.test',pw)
 for path in ['/admin/doh/logs','/admin/doh/overview','/admin/doh/rules','/admin/doh/alerts','/admin/users/'+str(uid)+'/doh']:
  Client().call(path,status=401);u.call(path,status=403)
 assert a.call('/admin/doh/overview')[0]=={'enabled':False};assert a.call('/admin/stats')[0]['doh_enabled']==False
 a.call('/admin/doh/rules','POST',dict(name='csrf',kind='queries',window_minutes=1,threshold=10,action='alert',enabled=True),403,{'X-CSRF-Token':'bad'})
 toggle(True);save();fixture_ready()
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit,prices) VALUES(100,'DoH plan',30,1000000,10,'{}'); INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash,agent_version,core_version) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('"+hashlib.sha256(b'a'*64).hexdigest()+"','hex'),'0.10.4','1.14.4-yjunit.5')")
 nid=a.call('/admin/nodes','POST',dict(name='DoH test',server_id=100,address='hk01.nodes.example.test',port=20443,sni='node.example.test',insecure=False,padding=[],cert_mode='self_signed',cert_domain='node.example.test',acme_email='',certificate='',private_key='',enabled=True,plan_ids=[100]))[0]['id']
 gid=a.call('/admin/grants','POST',{'user_id':uid,'plan_id':100})[0]['id'];zid=a.call('/admin/doh/zones','POST',{'name':'nodes.example.test','enabled':True})[0]['id'];a.call('/admin/doh/records','POST',{'zone_id':zid,'name':'hk01.nodes.example.test','record_type':'A','value':'203.0.113.9','ttl':60,'enabled':True})
 t=token(u);url=u.call('/subscription')[0]['url'];assert a.call('/admin/users/'+str(uid)+'/doh')[0]['url'].endswith('/'+t);time.sleep(2.2)
 passed('migration, authentication, CSRF, disabled overview and per-user DoH link')
 if time.time()%60>55:time.sleep(61-time.time()%60)
 for _ in range(5):dns(t)
 dns(t,ip='203.0.114.5',ua='second-client');dns(t,ua='',name='missing.nodes.example.test');dns('0'*64,expected=403)
 wait_for(lambda:int(sql('SELECT COALESCE(sum(hits),0) FROM doh_access_logs'))>=8)
 rows=a.call('/admin/doh/logs?user=monitor%40example.test&ip=203.0.113.5&ua=fixture-client&outcome=success')[0]['items'];assert len(rows)==1 and rows[0]['hits']==5,rows
 assert rows[0]['user_name']=='monitor' and 'generation' not in rows[0] and t not in json.dumps(rows)
 assert len(a.call('/admin/doh/logs?outcome=nxdomain')[0]['items'])==1
 assert len(a.call('/admin/doh/logs?outcome=denied')[0]['items'])==1
 assert a.call('/admin/doh/logs?user='+urllib.parse.quote("'; DROP TABLE users;--"))[0]['items']==[]
 a.call('/admin/doh/logs?limit=100000',status=400);a.call('/admin/doh/logs?outcome=invalid-sql',status=400)
 metrics=a.call('/admin/doh/overview')[0];assert metrics['today']['queries']==8 and metrics['today']['successes']==6 and len(metrics['trend'])==24,metrics
 passed('minute aggregation, user/email/IP/UA/result filters, literal injection input and exact query/success metrics')
 # A failing DB log insert must retain its batch, not block successful DNS answers or double counts.
 sql("CREATE FUNCTION fixture_fail_logs() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'fixture write outage'; END $$; CREATE TRIGGER fixture_fail_logs BEFORE INSERT ON doh_access_logs FOR EACH STATEMENT EXECUTE FUNCTION fixture_fail_logs()")
 for _ in range(12):dns(t,ua='retry-write')
 wait_for(lambda:a.call('/admin/doh/logs')[0]['queued']>0)
 time.sleep(2.5)
 sql('DROP TRIGGER fixture_fail_logs ON doh_access_logs; DROP FUNCTION fixture_fail_logs()')
 wait_for(lambda:int(sql("SELECT COALESCE(sum(hits),0) FROM doh_access_logs WHERE user_agent='retry-write'"))==12)
 wait_for(lambda:a.call('/admin/doh/logs')[0]['queued']==0)
 assert a.call('/admin/doh/overview')[0]['today']['queries']==20
 passed('temporary log-write failure leaves DNS available, retains/retries bounded batch and preserves exact counts')

 headers={'Authorization':'Bearer '+'a'*64}
 config=a.call('/agent/config',headers=headers)[0];assert any(x['grant_id']==gid for n in config['nodes'] for x in n['users'])
 admit=lambda:sql(f"SELECT agent_device_admit_v2(100,{nid},{gid},'203.0.113.5',decode('"+hashlib.sha256(b'a'*64).hexdigest()+"','hex'))")
 assert admit()=='t';epoch=config['revision'];pw_before=sql(f'SELECT password FROM proxy_credentials WHERE user_id={uid}')
 edit(uid,True);frozen=u.call('/subscription')[0];assert frozen['frozen'] and frozen['url'] is None and not frozen['nodes'] and frozen['grant'] is None and 'url' not in frozen['private_doh']
 sub(url,404);dns(t,expected=403);u.call('/subscription/rotate','POST',{},400);assert admit()=='f'
 batch_devices=json.dumps([{'i':0,'grant_id':gid,'node_id':nid,'ip':'203.0.113.5'}]);assert json.loads(sql("SELECT agent_refresh_devices_v3(100,'"+batch_devices+"'::jsonb,true,decode('"+hashlib.sha256(b'a'*64).hexdigest()+"','hex'))"))['approved']==[]
 config=a.call('/agent/config',headers=headers)[0];assert config['revision']!=epoch and all(x['grant_id']!=gid for n in config['nodes'] for x in n['users'])
 a.call('/admin/users/'+str(uid)+'/doh',status=400)
 edit(uid,False);next_t=token(u);next_url=u.call('/subscription')[0]['url'];assert next_t!=t and next_url!=url and pw_before!=sql(f'SELECT password FROM proxy_credentials WHERE user_id={uid}')
 dns(t,expected=403);sub(url,404);dns(next_t);sub(next_url);assert admit()=='t';t=next_t
 passed('freeze hides user subscription, denies public subscription/DoH/device admission, removes agent config, thaw rotates all credentials')
 version=a.call('/admin/users/'+str(uid))[0]['edit_version'];a.call('/admin/users/'+str(uid)+'/rotate','POST',{'version':version});old=t;t=token(u);assert t!=old;dns(old,expected=403)
 passed('administrator subscription reset also revokes old DoH token')
 # Move only the isolated policy watermark back to model activity in the next complete minute.
 sql(f"UPDATE users SET subscription_policy_at='epoch' WHERE id={uid}")
 dns(t,ip='198.51.100.1');dns(t,ip='198.51.101.2');wait_for(lambda:int(sql("SELECT count(DISTINCT client_ip) FROM doh_access_logs WHERE generation=decode('"+hashlib.sha256(t.encode()).hexdigest()+"','hex')"))==2)
 rid=rule('多IP告警');check();al=alert(rid,uid);assert al['state']=='open' and al['value']==2 and not al['subscription_frozen'];check();assert len(a.call('/admin/doh/alerts?rule_id='+str(rid))[0]['items'])==1
 al=alert(rid,uid);a.call(f"/admin/doh/alerts/{al['id']}/handle",'POST',{'action':'ignore','hours':1,'version':al['version']});check();assert alert(rid,uid)['state']=='ignored'
 a.call(f"/admin/doh/alerts/{al['id']}/handle",'POST',{'action':'freeze','version':al['version']},409)
 freeze_rule=rule('自动冻结','freeze');check();al=alert(freeze_rule,uid);assert al['state']=='handled' and al['subscription_frozen'];dns(t,expected=403)
 edit(uid,False);t=token(u);check();assert not a.call('/admin/users/'+str(uid))[0]['subscription_frozen']
 passed('rules detect sharing, deduplicate, ignore with stale-action protection, freeze automatically, and do not re-freeze thawed credentials from old logs')
 # New generation + new events can be acted on manually; old alerts cannot disable it.
 sql('UPDATE doh_alert_rules SET enabled=false');sql(f"UPDATE users SET subscription_policy_at='epoch' WHERE id={uid}")
 dns(t,ip='198.51.100.3');dns(t,ip='198.51.101.4');wait_for(lambda:int(sql("SELECT COALESCE(sum(hits),0) FROM doh_access_logs WHERE generation=decode('"+hashlib.sha256(t.encode()).hexdigest()+"','hex')"))>=2)
 manual=rule('人工处理');check();al=alert(manual,uid);a.call(f"/admin/doh/alerts/{al['id']}/handle",'POST',{'action':'disable_user','version':al['version']});u.call('/me',status=401);dns(t,expected=403);assert a.call('/admin/users/'+str(uid))[0]['subscription_frozen']
 edit(uid,False,True);u.login('monitor@example.test',pw);t=token(u);sql('UPDATE doh_alert_rules SET enabled=false')
 passed('manual account disable revokes sessions and subscription; explicit administrator restore works')
 # Automatic action must never disable an administrator.
 aid=a.call('/me')[0]['user']['id'];a.call('/admin/grants','POST',{'user_id':aid,'plan_id':100});ta=token(a);dns(ta,ip='192.0.2.1');dns(ta,ip='192.0.3.2');wait_for(lambda:int(sql(f'SELECT COALESCE(sum(hits),0) FROM doh_access_logs WHERE user_id={aid}'))>=2)
 ar=rule('管理员保护','disable_user');check();aa=alert(ar,aid);assert aa['state']=='open' and aa['user_enabled'] and '管理员' in aa['note'];check();assert '管理员' in alert(ar,aid)['note']
 # Exercise every supported aggregate against real logged requests, including empty UA.
 a.call(f"/admin/doh/alerts/{aa['id']}/handle",'POST',{'action':'disable_user','version':alert(ar,aid)['version']},400)
 dns(ta,ip='192.0.4.3',ua='');dns(ta,ua='alternate');dns(ta,name='bad-one.nodes.example.test');dns(ta,name='bad-two.nodes.example.test')
 wait_for(lambda:int(sql(f'SELECT COALESCE(sum(hits),0) FROM doh_access_logs WHERE user_id={aid}'))>=6)
 for kind,expr in [('distinct_networks','count(DISTINCT client_net)'),('distinct_agents','count(DISTINCT user_agent)'),('queries','sum(hits)'),('failures',"sum(hits) FILTER(WHERE outcome<>'success')"),('nxdomain',"sum(hits) FILTER(WHERE outcome='nxdomain')")]:
  rid_kind=rule('aggregate '+kind,kind=kind);check();expected=int(sql(f'SELECT {expr} FROM doh_access_logs WHERE user_id={aid}'));assert alert(rid_kind,aid)['value']==expected,(kind,expected)
 a.call('/admin/doh/rules','POST',dict(name='invalid',kind="queries);DROP TABLE users;--",window_minutes=1,threshold=1,action='alert',enabled=True),400)
 passed('all six rule aggregates including empty UA, invalid rule injection, and self-administrator disable protection')
 current=a.call('/admin/doh/rules')[0]['items'];rr=next(x for x in current if x['id']==ar)
 a.call('/admin/doh/rules/'+str(ar),'DELETE',{'version':rr['version']});assert alert(ar,aid)['id']==aa['id']
 a.call('/admin/doh/rules/'+str(ar),'DELETE',{'version':rr['version']},409)
 passed('administrator auto-action protection, rule deletion retains alert history and stale version is rejected')
 # Old rows are unavailable immediately and physically pruned after worker startup.
 sql("INSERT INTO doh_access_logs(bucket,key,user_id,user_name,email,generation,client_ip,client_net,user_agent,qname,qtype,outcome,hits,last_seen) VALUES(now()-interval '8 days',decode('ab','hex'),0,'old','',decode('','hex'),'127.0.0.1','','old','old.test','A','success',1,now()-interval '8 days')")
 assert a.call('/admin/doh/logs?ua=old')[0]['items']==[]
 for _ in range(7):dns(t,ua='shutdown-tail')
 process.terminate();process.wait(timeout=10);start();wait_for(lambda:sql("SELECT count(*) FROM doh_access_logs WHERE bucket<now()-interval '7 days'")=='0');a.login(email,secret);u.login('monitor@example.test',pw);assert token(u)==t
 assert int(sql("SELECT COALESCE(sum(hits),0) FROM doh_access_logs WHERE user_agent='shutdown-tail'"))==7
 assert t not in (root/'server.log').read_text()
 passed('seven-day retention, graceful shutdown drains pending logs, token persistence and absence of raw token in logs')
 sql('UPDATE doh_alert_rules SET enabled=false')
 for i in range(45):dns(t,name=f'pager-{i}.nodes.example.test',ua='pagination')
 wait_for(lambda:int(sql("SELECT count(*) FROM doh_access_logs WHERE user_agent='pagination'"))==45)
 config=root/'monitor-browser.json';config.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'user_email':'monitor@example.test','user_password':pw,'user_id':uid,'output':str(root)}));config.chmod(0o600)
 if os.environ.get('ASTRIVA_DOH_BROWSER')=='1':subprocess.run(['node',str(Path(__file__).with_name('doh-monitor-browser.mjs')),str(config)],check=True)
 print('ALL',len(checks),'DOH MONITOR/FREEZE GROUPS PASSED');print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 upstream.shutdown();server.shutdown();server.server_close();log.close()
