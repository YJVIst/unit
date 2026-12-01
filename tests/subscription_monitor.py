#!/usr/bin/env python3
"""Real isolated DB/HTTP subscription logging, firewall, lifecycle and evidence tests."""
import os,sys,hashlib,http.server,threading
from pathlib import Path
from postgres_binary import binary_sql
new_binary=str(Path(sys.argv[1]).resolve())
if os.environ.get('ASTRIVA_UPGRADE_FROM'):sys.argv[1]=os.environ['ASTRIVA_UPGRADE_FROM']
source=Path(__file__).with_name('api.py').read_text()
exec(compile(source[:source.index('\ntry:\n')],str(Path(__file__).with_name('api.py')),'exec'))
binary=new_binary;env['ASTRIVA_TRUST_PROXY']='true'
# Reuse only the local Telegram protocol simulator and binding helper.
tg=Path(__file__).with_name('doh_telegram.py').read_text()
exec(tg[tg.index('messages = []'):tg.index('\ndef jobs(')])
exec(tg[tg.index('def bind('):tg.index('\ntry:\n start();')])
base='/admin/subscription-monitor'
def wait_for(fn,seconds=20):
 end=time.monotonic()+seconds
 while time.monotonic()<end:
  if fn():return
  time.sleep(.15)
 raise AssertionError('Timed out waiting for observable subscription state')
def pull(token=None,ip='203.0.113.5',ua='fixture-client',fmt='base64',method='GET',expected=200,query=None):
 path='/subscribe/'+(token if token is not None else t)+'?'+(urllib.parse.urlencode({'format':fmt}) if query is None else query)
 req=urllib.request.Request(origin+path,method=method,headers={'User-Agent':ua,'X-Real-IP':ip,'CF-IPCountry':'CN'})
 try:r=urllib.request.urlopen(req,timeout=20)
 except urllib.error.HTTPError as e:r=e
 b=r.read();assert r.status==expected,(r.status,expected,b[:120])
 if method=='HEAD':assert not b
 if expected==200:assert r.headers.get('Cache-Control')=='no-store'
 return b
def logs(**f):return a.call(base+'/logs?'+urllib.parse.urlencode(f))[0]
def rule(name='IP 告警',kind='distinct_ips',action='alert',threshold=1):
 return a.call(base+'/rules','POST',dict(name=name,kind=kind,window_minutes=10,threshold=threshold,action=action,enabled=True))[0]['id']
def check():
 sql("DELETE FROM rate_limits WHERE key LIKE 'subscription-alert-check:%'");a.call(base+'/alerts/check','POST',{})
def al(rid,user=None):return next(v for v in a.call(base+'/alerts?rule_id='+str(rid))[0]['items'] if v['user_id']==(uid if user is None else user))
def evidence(v,**kw):return a.call(base+f"/alerts/{v['id']}/evidence?"+urllib.parse.urlencode(kw))[0]
def edit(frozen,enabled=True):
 v=a.call('/admin/users/'+str(uid))[0];g=v['grant'];body=dict(name=v['name'],email=v['email'],password='',inviter_email=v.get('inviter_email') or '',commission_bps=v.get('commission_bps'),balance_cents=v['balance_cents'],enabled=enabled,role=v['role'],device_limit=v.get('device_limit'),plan_id=g['plan_id'] if g else None,quota_bytes=g['quota_bytes'] if g else None,used_bytes=None,expires_at=g['expires_at'] if g else None,one_time=bool(g and g.get('one_time')),version=v['edit_version'],subscription_frozen=frozen)
 a.call('/admin/users/'+str(uid),'PUT',body)
def token():return u.call('/subscription')[0]['url'].rsplit('/',1)[-1].split('?')[0]
def policy(**kw):
 v=a.call('/admin/subscription-access')[0];v['config'].update(kw);return a.call('/admin/subscription-access','PUT',{'config':v['config'],'version':v['version']})[0]
def jobs(rid):return json.loads(sql("SELECT coalesce(json_agg(to_jsonb(j)),'[]') FROM telegram_jobs j WHERE dedupe LIKE 'subscription-alert:%' AND split_part(dedupe,':',2)::bigint IN (SELECT id FROM subscription_alerts WHERE rule_id="+str(rid)+")"))
try:
 old_version=sql('SELECT max(version) FROM _sqlx_migrations');sql("UPDATE subscription_access SET config=jsonb_set(config,'{ua_deny}','[\"legacy-blocked\"]'),version=version+1")
 before=sql('SELECT config::text FROM subscription_access');start();a=Client();a.login(email,secret);aid=a.call('/me')[0]['user']['id']
 assert sql('SELECT max(version) FROM _sqlx_migrations')=='53' and sql('SELECT config::text FROM subscription_access')==before
 assert not a.call('/admin/doh')[0]['enabled']
 u=Client();pw='Subscription-monitor-fixture-2026';uid=u.call('/register','POST',{'email':'subscription@example.test','name':'订阅测试','password':pw},201)[0]['user']['id'];u.login('subscription@example.test',pw)
 for path in [base+'/logs',base+'/rules',base+'/alerts',base+'/alerts/1/evidence']:
  Client().call(path,status=401);u.call(path,status=403)
 a.call(base+'/rules','POST',dict(name='csrf',kind='requests',window_minutes=10,threshold=1,action='alert',enabled=True),403,{'X-CSRF-Token':'bad'})
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit,prices) VALUES(100,'订阅套餐',30,1000000,10,'{}'); INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash,agent_version,core_version) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('"+hashlib.sha256(b'a'*64).hexdigest()+"','hex'),'0.10.4','1.14.4-yjunit.5')")
 a.call('/admin/nodes','POST',dict(name='订阅测试节点',server_id=100,address='node.example.test',port=20443,sni='node.example.test',insecure=False,padding=[],cert_mode='self_signed',cert_domain='node.example.test',acme_email='',certificate='',private_key='',enabled=True,plan_ids=[100]))
 a.call('/admin/grants','POST',{'user_id':uid,'plan_id':100});t=token();sql(f"UPDATE users SET subscription_policy_at='epoch' WHERE id={uid}")
 if time.time()%60>55:time.sleep(61-time.time()%60)
 for _ in range(3):pull()
 pull(method='HEAD');pull(ua='alternate',ip='203.0.114.5',fmt='sing-box');pull('f'*64,expected=404);pull('bad',expected=404);pull(fmt='unrecognized',expected=400);pull(method='POST',expected=405);pull(query='format=base64&format=clash',expected=400)
 wait_for(lambda:int(sql('SELECT coalesce(sum(hits),0) FROM subscription_access_logs'))==10)
 rows=logs(user='subscription@example.test',ua='fixture-client',name='base64',method='GET',outcome='success')['items'];assert len(rows)==1 and rows[0]['hits']==3 and rows[0]['http_status']==200
 assert len(logs(method='HEAD')['items'])==1 and logs(outcome='invalid_token')['items'][0]['user_id']==0
 assert logs(user="';DROP TABLE users;--")['items']==[]
 a.call(base+'/logs?limit=100000',status=400);a.call(base+'/logs?outcome=sql',status=400)
 content=json.dumps(logs());assert t not in content and 'generation' not in content and 'password' not in content
 passed('schema '+old_version+' to 53 keeps firewall; DoH-independent log capture, GET/HEAD/errors, exact minute aggregation, admin/CSRF and safe filters')
 policy(ua_deny=['fixture-client']);pull(expected=404);wait_for(lambda:bool(logs(outcome='blocked')['items']))
 row=logs(outcome='blocked')['items'][0];assert row['user_id']==uid and row['blocked_by']=='ua_deny'
 policy(ua_deny=[])
 # Real shared city + ASN readers, no live network lookups.
 for key,column in [('ASTRIVA_TEST_CITY_MMDB','geo_data'),('ASTRIVA_TEST_ASN_MMDB','asn_data')]:
  data=Path(os.environ[key]).read_bytes();binary_sql(env["DATABASE_URL"],f"UPDATE subscription_access SET {column}=$1::bytea,version=version+1",[data])
 time.sleep(1.2);pull(ip='8.8.8.8',ua='geo');wait_for(lambda:bool(logs(ua='geo')['items']))
 loc=logs(ua='geo')['items'][0];assert loc['country']=='US' and loc['location']['asn']==15169 and loc['location']['network_organization']
 policy(country_allow=['CN']);pull(ip='8.8.8.8',ua='geo-denied',expected=404);policy(country_allow=[])
 passed('existing firewall enforces immediately, blocked requests attributed safely; shared MaxMind city/ASN and forged-country protection')
 # A log DB outage must not alter successful subscription downloads or lose/replay counts.
 sql("CREATE FUNCTION fixture_log_fail() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'fixture write outage'; END $$; CREATE TRIGGER fixture_log_fail BEFORE INSERT ON subscription_access_logs FOR EACH STATEMENT EXECUTE FUNCTION fixture_log_fail()")
 for _ in range(4):pull(ua='retry')
 wait_for(lambda:logs()['queued']>0);time.sleep(2.5);sql('DROP TRIGGER fixture_log_fail ON subscription_access_logs; DROP FUNCTION fixture_log_fail()')
 wait_for(lambda:int(sql("SELECT coalesce(sum(hits),0) FROM subscription_access_logs WHERE user_agent='retry'"))==4)
 sql("DELETE FROM rate_limits WHERE key LIKE 'subscription:%'")
 with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:list(pool.map(lambda _:pull(ua='concurrent'),range(40)))
 wait_for(lambda:int(sql("SELECT coalesce(sum(hits),0) FROM subscription_access_logs WHERE user_agent='concurrent'"))==40)
 passed('log storage outage retries without blocking subscription; 40 concurrent downloads counted exactly once')
 cfg=a.call('/admin/telegram')[0];a.call('/admin/telegram','PUT',{'enabled':True,'guide':True,'token':'9001:local_subscription_fixture_123456789','base_url':'https://panel.example.test','version':cfg['version']});bind(a,201,1);bind(u,101,2)
 rid=rule();check();item=al(rid);assert item['state']=='open';check();assert len(a.call(base+'/alerts?rule_id='+str(rid))[0]['items'])==1
 wait_for(lambda:len(jobs(rid))==1 and jobs(rid)[0]['status']=='sent');assert jobs(rid)[0]['user_id']==aid and '订阅异常告警' in jobs(rid)[0]['body'] and t not in jobs(rid)[0]['body']
 ev=evidence(item,dimension='ip',limit=20);assert ev['total']>=3 and next(x for x in ev['items'] if x['value']=='8.8.8.8')['location']['asn']==15169
 assert evidence(item,dimension='query')['items'] and evidence(item,search="';DROP TABLE users;--")['items']==[]
 # Complete evidence pagination, including more than one page of distinct IPs.
 generation=hashlib.sha256(t.encode()).hexdigest()
 sql("INSERT INTO subscription_access_logs(bucket,key,user_id,user_name,email,generation,client_ip,client_net,user_agent,template,method,outcome,http_status,hits,last_seen) SELECT date_trunc('minute',now()),sha256(convert_to('evidence'||i,'UTF8')),"+str(uid)+",'订阅测试','subscription@example.test',decode('"+generation+"','hex'),'198.51.100.'||i,'198.51.100.0/24','fixture-evidence','base64','GET','success',200,1,now() FROM generate_series(1,65) i")
 check();item=al(rid);ev=evidence(item,dimension='ip',limit=20);seen=[]
 for page in range(1,8):
  part=evidence(item,dimension='ip',page=page,limit=20,version=ev['alert']['version']);seen+=part['items']
  if not part['has_more']:break
 assert len(seen)==ev['total'] and len(seen)>=65
 a.call(base+f"/alerts/{item['id']}/handle",'POST',{'action':'ignore','hours':1,'version':item['version']});check();assert len(jobs(rid))==1
 a.call(base+f"/alerts/{item['id']}/handle",'POST',{'action':'freeze','version':item['version']},409)
 sql('UPDATE subscription_alert_rules SET enabled=false')
 passed('alert rule evaluation, admin-only Telegram dedupe, complete persistent geo evidence, pagination, ignore and stale-action protection')
 # Rotation invalidates old-generation automatic and manual actions.
 u.call('/subscription/rotate','POST',{});old=t;t=token();pull(old,expected=404)
 oldrule=rule('旧链接保护');check();assert a.call(base+'/alerts?rule_id='+str(oldrule))[0]['items']==[]
 sql(f"UPDATE subscription_alerts SET state='open' WHERE id={item['id']}");item=al(rid)
 a.call(base+f"/alerts/{item['id']}/handle",'POST',{'action':'freeze','version':item['version']},400)
 assert not a.call('/admin/users/'+str(uid))[0]['subscription_frozen']
 sql(f"UPDATE users SET subscription_policy_at='epoch' WHERE id={uid}");pull(ip='192.0.2.1');pull(ip='192.0.3.1');wait_for(lambda:int(sql("SELECT count(*) FROM subscription_access_logs WHERE generation=decode('"+hashlib.sha256(t.encode()).hexdigest()+"','hex')"))>=2)
 freeze=rule('自动冻结',action='freeze');check();assert al(freeze)['subscription_frozen'];pull(expected=404);assert u.call('/subscription')[0]['frozen']
 edit(False);old=t;t=token();assert t!=old;check();assert not a.call('/admin/users/'+str(uid))[0]['subscription_frozen'];pull()
 sql('UPDATE subscription_alert_rules SET enabled=false')
 passed('revoked token cannot trigger new or stale manual actions; freeze revokes subscription, thaw rotates credentials and does not immediately re-freeze')
 # Expired or exhausted grants never receive automatic punitive actions.
 sql(f"UPDATE users SET subscription_policy_at='epoch' WHERE id={uid}");pull(ip='192.0.2.1');pull(ip='192.0.3.1');wait_for(lambda:int(sql("SELECT count(*) FROM subscription_access_logs WHERE generation=decode('"+hashlib.sha256(t.encode()).hexdigest()+"','hex')"))>=2)
 expired=rule('到期保护',action='disable_user');sql(f"UPDATE grants SET expires_at=now()-interval '1 second' WHERE user_id={uid}");pull(expected=403);check();assert a.call(base+'/alerts?rule_id='+str(expired))[0]['items']==[]
 sql(f"UPDATE grants SET expires_at=now()+interval '30 days',enabled=true,upload=quota_bytes WHERE user_id={uid}");pull(expected=403);check();assert a.call(base+'/alerts?rule_id='+str(expired))[0]['items']==[]
 sql(f"UPDATE grants SET upload=0 WHERE user_id={uid}");check();assert not a.call('/admin/users/'+str(uid))[0]['enabled'];pull(expected=404)
 edit(False,True);u.login('subscription@example.test',pw);t=token();sql('UPDATE subscription_alert_rules SET enabled=false')
 a.call('/admin/grants','POST',{'user_id':aid,'plan_id':100});ta=a.call('/subscription')[0]['url'].rsplit('/',1)[-1];sql(f"UPDATE users SET subscription_policy_at='epoch' WHERE id={aid}");pull(ta,ip='192.0.2.1');pull(ta,ip='192.0.3.1');wait_for(lambda:int(sql(f'SELECT count(DISTINCT client_ip) FROM subscription_access_logs WHERE user_id={aid}'))>=2)
 protect=rule('管理员保护',action='disable_user');check();assert al(protect,aid)['user_enabled'] and '管理员' in al(protect,aid)['note'];sql('UPDATE subscription_alert_rules SET enabled=false')
 passed('expired/exhausted grant protection, automatic account disable and protected administrator handling')
 sql("INSERT INTO subscription_access_logs(bucket,key,user_id,user_name,email,generation,client_ip,client_net,user_agent,template,method,outcome,http_status,hits,last_seen) VALUES(now()-interval '8 days',decode('ab','hex'),0,'old','',decode('','hex'),'127.0.0.1','','old','base64','GET','success',200,1,now()-interval '8 days')")
 assert logs(ua='old')['items']==[]
 for _ in range(3):pull(ua='shutdown-tail')
 process.terminate();process.wait(timeout=15);start();a.login(email,secret);u.login('subscription@example.test',pw)
 wait_for(lambda:sql("SELECT count(*) FROM subscription_access_logs WHERE bucket<now()-interval '7 days'")=='0')
 assert sql("SELECT sum(hits) FROM subscription_access_logs WHERE user_agent='shutdown-tail'")=='3'
 assert evidence(item,dimension='ip')['total']>=65
 passed('seven-day retention, graceful shutdown drains subscription buffer, alert evidence survives cleanup and restart')
 config=root/'subscription-browser.json';config.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'user_email':'subscription@example.test','user_password':pw,'output':str(root)}));config.chmod(0o600)
 if os.environ.get('ASTRIVA_SUBSCRIPTION_BROWSER')=='1':subprocess.run(['node',str(Path(__file__).with_name('subscription-monitor-browser.mjs')),str(config)],check=True)
 print('ALL',len(checks),'SUBSCRIPTION MONITOR GROUPS PASSED');print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=15)
 bot.shutdown();bot.server_close();log.close()
