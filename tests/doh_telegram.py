#!/usr/bin/env python3
"""Isolated PostgreSQL, real DNS requests and loopback Telegram delivery tests."""
from pathlib import Path
source = Path(__file__).with_name('doh_monitor.py').read_text()
exec(compile(source[:source.index('\ntry:\n start();')], str(Path(__file__).with_name('doh_monitor.py')), 'exec'))
messages = []
bot_state = {'fail': False, 'webhook': {}}
class Bot(http.server.BaseHTTPRequestHandler):
 def log_message(self, *args): pass
 def do_POST(self):
  body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
  method = self.path.rsplit('/', 1)[-1]
  if method == 'getMe': result = {'id': 9001, 'is_bot': True, 'username': 'doh_fixture_bot'}
  elif method == 'setWebhook': bot_state['webhook'] = body; result = True
  elif method == 'sendMessage':
   if bot_state['fail']:
    self.send_response(200); self.end_headers(); self.wfile.write(b'{"ok":false}'); return
   messages.append(body); result = {'message_id': len(messages)}
  else: raise AssertionError(method)
  data = json.dumps({'ok': True, 'result': result}).encode()
  self.send_response(200); self.send_header('Content-Type', 'application/json'); self.end_headers(); self.wfile.write(data)
bot = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Bot)
threading.Thread(target=bot.serve_forever, daemon=True).start()
env['ASTRIVA_TELEGRAM_TEST_API'] = f'http://127.0.0.1:{bot.server_port}'
def jobs(rid=None):
 where = '' if rid is None else f' AND split_part(j.dedupe,\':\',2)::bigint IN (SELECT id FROM doh_alerts WHERE rule_id={rid})'
 return json.loads(sql("SELECT coalesce(json_agg(to_jsonb(j) ORDER BY id),'[]') FROM telegram_jobs j WHERE dedupe LIKE 'doh-alert:%'" + where))
def bind(client, chat, update):
 key = client.call('/telegram/bind-key', 'POST', {})[0]['key']
 wh = bot_state['webhook']
 req = urllib.request.Request(origin + urllib.parse.urlsplit(wh['url']).path, data=json.dumps({'update_id':update,'message':{'message_id':update,'chat':{'id':chat,'type':'private'},'from':{'id':chat},'text':'/start '+key}}).encode(), headers={'Content-Type':'application/json','X-Telegram-Bot-Api-Secret-Token':wh['secret_token']})
 assert urllib.request.urlopen(req).status == 200
try:
 start(); a = Client(); a.login(email, secret); aid = a.call('/me')[0]['user']['id']
 u = Client(); pw = 'Doh-telegram-fixture-password-2026'
 uid = u.call('/register','POST',{'email':'monitor@example.test','name':'告警测试','password':pw},201)[0]['user']['id']; u.login('monitor@example.test',pw)
 staff = Client(); sid = staff.call('/register','POST',{'email':'staff@example.test','name':'客服测试','password':pw},201)[0]['user']['id']; staff.login('staff@example.test',pw)
 toggle(True); save(); fixture_ready()
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit,prices) VALUES(100,'DoH plan',30,1000000,10,'{}')")
 sql("INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('"+hashlib.sha256(b'a'*64).hexdigest()+"','hex')); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) VALUES(100,100,'DoH fixture','hk01.nodes.example.test',20443,'node.example.test','acme','node.example.test'); INSERT INTO node_plans VALUES(100,100)")
 a.call('/admin/grants','POST',{'user_id':uid,'plan_id':100})
 zid = a.call('/admin/doh/zones','POST',{'name':'nodes.example.test','enabled':True})[0]['id']
 a.call('/admin/doh/records','POST',{'zone_id':zid,'name':'hk01.nodes.example.test','record_type':'A','value':'203.0.113.9','ttl':60,'enabled':True})
 t = token(u); sql(f"UPDATE users SET subscription_policy_at='epoch' WHERE id={uid}")
 dns(t,ip='198.51.100.1'); dns(t,ip='198.51.101.2')
 wait_for(lambda: int(sql(f'SELECT count(DISTINCT client_ip) FROM doh_access_logs WHERE user_id={uid}'))==2)
 disabled = rule('机器人未启用'); check(); assert alert(disabled, uid)['state']=='open' and jobs()==[]
 sql('UPDATE doh_alert_rules SET enabled=false')
 telegram_cfg = a.call('/admin/telegram')[0]
 a.call('/admin/telegram','PUT',{'enabled':True,'guide':True,'token':'9001:local_DOH_protocol_fixture_123456789','base_url':'https://panel.example.test','version':telegram_cfg['version']})
 bind(a,201,1); bind(u,101,2); bind(staff,301,3); sql(f"UPDATE users SET role='support' WHERE id={sid}")
 passed('disabled Telegram does not enqueue; real bot configuration and binding handshake')
 rid = rule('IP 超限 <>&'); check(); al = alert(rid,uid)
 wait_for(lambda: len(jobs(rid))==1 and jobs(rid)[0]['status']=='sent')
 job = jobs(rid)[0]; assert job['user_id']==aid and job['admin_required'] and job['ticket_id'] is None
 body=job['body']; assert all(v in body for v in ['monitor@example.test','告警测试','IP 超限 <>&','来源 IP 数：2','仅告警','HKT']) and t not in body and '/dns-query/' not in body
 assert any(m['chat_id']==201 and m['text'].endswith(body) and 'parse_mode' not in m for m in messages)
 sql("DELETE FROM rate_limits WHERE key LIKE 'doh-alert-check:%'")
 with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
  list(pool.map(lambda _:a.call('/admin/doh/alerts/check','POST',{}), range(2)))
 assert len(jobs(rid))==1
 passed('real delivery only to bound administrator, escaped-as-plain-text content, no tokens, concurrent/open-alert deduplication')
 al=alert(rid,uid); a.call(f"/admin/doh/alerts/{al['id']}/handle",'POST',{'action':'ignore','hours':1,'version':al['version']})
 check(); assert len(jobs(rid))==1
 # Advance only the isolated fixture watermark to model fresh requests after ignore ends.
 sql(f"UPDATE doh_alerts SET ignore_until=now()-interval '1 second',handled_at=now()-interval '2 minutes' WHERE id={al['id']}")
 check(); wait_for(lambda: len(jobs(rid))==2 and all(j['status']=='sent' for j in jobs(rid)))
 assert jobs(rid)[0]['dedupe']!=jobs(rid)[1]['dedupe']
 sql('UPDATE doh_alert_rules SET enabled=false')
 freeze=rule('冻结测试','freeze')
 sql("CREATE FUNCTION fixture_fail_alert_job() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.dedupe LIKE 'doh-alert:%' THEN RAISE EXCEPTION 'fixture queue outage'; END IF; RETURN NEW; END $$; CREATE TRIGGER fixture_fail_alert_job BEFORE INSERT ON telegram_jobs FOR EACH ROW EXECUTE FUNCTION fixture_fail_alert_job()")
 sql("DELETE FROM rate_limits WHERE key LIKE 'doh-alert-check:%'")
 a.call('/admin/doh/alerts/check','POST',{},400)
 assert jobs(freeze)==[] and not a.call('/admin/users/'+str(uid))[0]['subscription_frozen']
 sql('DROP TRIGGER fixture_fail_alert_job ON telegram_jobs; DROP FUNCTION fixture_fail_alert_job()')
 check();assert alert(freeze,uid)['subscription_frozen']
 wait_for(lambda: len(jobs(freeze))==1 and jobs(freeze)[0]['status']=='sent')
 assert '已冻结订阅与 DoH 令牌' in jobs(freeze)[0]['body'];dns(t,expected=403)
 passed('ignore suppresses repeats, new occurrence re-notifies, freeze action and notification commit together')
 edit(uid,False);t=token(u);sql('UPDATE doh_alert_rules SET enabled=false');sql(f"UPDATE users SET subscription_policy_at='epoch' WHERE id={uid}")
 dns(t,ip='198.51.100.1');dns(t,ip='198.51.101.2');wait_for(lambda:int(sql("SELECT count(DISTINCT client_ip) FROM doh_access_logs WHERE generation=decode('"+hashlib.sha256(t.encode()).hexdigest()+"','hex')"))==2)
 bot_state['fail']=True
 retry=rule('投递重试');check();wait_for(lambda:len(jobs(retry))==1 and jobs(retry)[0]['attempts']>0)
 assert jobs(retry)[0]['status']=='pending';dns(t)
 bot_state['fail']=False;sql(f"UPDATE telegram_jobs SET next_at=now() WHERE id={jobs(retry)[0]['id']}")
 wait_for(lambda:jobs(retry)[0]['status']=='sent');assert len(jobs(retry))==1
 sql('UPDATE doh_alert_rules SET enabled=false')
 bot_state['fail']=True;cancel=rule('解绑取消');check();wait_for(lambda:len(jobs(cancel))==1 and jobs(cancel)[0]['attempts']>0)
 sql(f"DELETE FROM telegram_bindings WHERE user_id={aid};UPDATE telegram_jobs SET next_at=now() WHERE id={jobs(cancel)[0]['id']}")
 bot_state['fail']=False;wait_for(lambda:jobs(cancel)[0]['status']=='cancelled');bind(a,201,4)
 passed('delivery failures retry without blocking DNS; unbound administrator cannot receive queued notifications')
 sql('UPDATE doh_alert_rules SET enabled=false');off=rule('DoH 关闭测试');toggle(False);check();assert jobs(off)==[];toggle(True);fixture_ready()
 disable=rule('停用测试','disable_user');check();wait_for(lambda:len(jobs(disable))==1 and jobs(disable)[0]['status']=='sent')
 assert '已停用账户' in jobs(disable)[0]['body'];assert not alert(disable,uid)['user_enabled'];dns(t,expected=403)
 edit(uid,False,True);u.login('monitor@example.test',pw);sql('UPDATE doh_alert_rules SET enabled=false')
 a.call('/admin/grants','POST',{'user_id':aid,'plan_id':100});ta=token(a);sql(f"UPDATE users SET subscription_policy_at='epoch' WHERE id={aid}")
 dns(ta,ip='192.0.2.1');dns(ta,ip='192.0.3.1');wait_for(lambda:int(sql(f'SELECT count(DISTINCT client_ip) FROM doh_access_logs WHERE user_id={aid}'))==2)
 protect=rule('管理员保护','disable_user');check();wait_for(lambda:len(jobs(protect))==1 and jobs(protect)[0]['status']=='sent')
 assert '仅告警' in jobs(protect)[0]['body'] and '管理员账户仅告警' in jobs(protect)[0]['body'] and '已停用账户' not in jobs(protect)[0]['body']
 assert alert(protect,aid)['user_enabled'];sql('UPDATE doh_alert_rules SET enabled=false')
 passed('DoH off suppresses notifications; disable revokes access; protected administrator receives actual alert-only result')
 config=root/'layout-browser.json';config.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'user_email':'monitor@example.test','user_password':pw,'output':str(root)}));config.chmod(0o600)
 if os.environ.get('ASTRIVA_LAYOUT_BROWSER')=='1': subprocess.run(['node',str(Path(__file__).with_name('settings-security-layout.mjs')),str(config)],check=True)
 print('ALL',len(checks),'DOH TELEGRAM GROUPS PASSED'); print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 bot.shutdown();bot.server_close();upstream.shutdown();upstream.server_close();server.shutdown();server.server_close();log.close()
