#!/usr/bin/env python3
"""Focused payment/terms/filter/clone/job regressions; never touches a live database."""
from enrollment import renew
import pathlib,sys,os,json,uuid,hashlib,urllib.parse,urllib.request,urllib.error,time,subprocess,concurrent.futures
# Load only the isolated identity fixture, not its historical full regression suite.
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
def restart():
 global process
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 start()
def clear():sql('DELETE FROM rate_limits')
def wait(fn):
 for _ in range(100):
  if fn():return
  time.sleep(.1)
 raise AssertionError('Scheduled work did not finish')
def sign(f):return hashlib.md5(('&'.join(k+'='+str(f[k]) for k in sorted(f) if k not in ['sign','sign_type'] and f[k]!='')+'fixture-merchant-key').encode()).hexdigest()
def notification(url,**changes):
 f=dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(url).query));f={k:f[k] for k in ['pid','type','out_trade_no','name','money']};f.update(trade_status='TRADE_SUCCESS',trade_no='T'+f['out_trade_no'],sign_type='MD5');f.update(changes);f['sign']=sign(f);return f
def notify(f,status=200):
 try:r=urllib.request.urlopen(origin+'/payment/notify?'+urllib.parse.urlencode(f))
 except urllib.error.HTTPError as e:r=e
 data=r.read();assert r.status==status,(r.status,data[:150]);assert status!=200 or data==b'success'
try:
 start();a=Client();a.login(email,secret);u=Client();pw='Patch-fixture-password-2026';uid=u.call('/register','POST',{'email':'patch@example.test','name':'补丁测试','password':pw},201)[0]['user']['id'];u.login('patch@example.test',pw)
 pid=a.call('/admin/plans','POST',{'name':'补丁套餐','description':'逐行说明\n第二行','price_cents':1000,'duration_days':30,'traffic_bytes':100000000,'enabled':True,'prices':{'monthly':1000}})[0]['id']
 a.call('/admin/payment-methods/0','PUT',{'name':'微信','type':'wxpay','gateway':'https://merchant.example.test/submit.php','pid':'123','secret':'fixture-merchant-key','enabled':True,'fee_bps':350})
 mid=a.call('/payment-methods')[0]['items'][0]['id']
 def order():return u.call('/orders','POST',{'plan_id':pid,'cycle':'monthly','idempotency':str(uuid.uuid4())})[0]
 def checkout(o):
  amount=o['amount_cents'];balance=int(sql(f'SELECT balance_cents FROM users WHERE id={uid}'));held=0 if o['kind']=='topup' else min(amount,balance);fee=0 if o['kind']=='topup' or held==amount else (amount*350+5000)//10000
  return u.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':mid,'use_balance':True,'expected_external_cents':amount+fee-held})[0]
 sql(f'UPDATE users SET balance_cents=200 WHERE id={uid}')
 o=order();ch=checkout(o);assert o['number'].isdigit();f=notification(ch['url'],type='alipay');assert f['name'].isdigit() and f['out_trade_no'].isdigit() and len(f['out_trade_no'])==32
 assert ch['held_cents']==200 and ch['fee_cents']==35 and ch['external_cents']==835
 for change in [{'money':'8.34'},{'pid':'999'},{'type':'unknown'},{'trade_status':'WAIT_BUYER_PAY'}]:notify(notification(ch['url'],**change),400)
 bad=notification(ch['url'],type='alipay');bad['sign']='0'*32;notify(bad,400)
 notify(f);notify(f);assert sql(f"SELECT status FROM orders WHERE id={o['id']}")=='paid';assert sql(f"SELECT actual_type FROM payment_attempts WHERE order_id={o['id']}")=='alipay'
 notify(notification(ch['url'],type='alipay',trade_no='different'),400)
 assert sql(f"SELECT count(*) FROM balance_ledger WHERE order_id={o['id']} AND kind='payment_hold'")=='1'
 passed('signed WeChat-to-Alipay gateway switch succeeds; malformed/tampered/mismatched amount or merchant fails; duplicate callback never double-charges; numeric references and product names')
 clear();o=order();ch=checkout(o);sql(f"UPDATE payment_attempts SET external_number=replace(id::text,'-','') WHERE order_id={o['id']}");old=sql(f"SELECT external_number FROM payment_attempts WHERE order_id={o['id']}")
 f=notification(ch['url'],out_trade_no=old,type='alipay');notify(f);assert sql(f"SELECT status FROM orders WHERE id={o['id']}")=='paid'
 o=order();ch=checkout(o);u.call('/orders/'+str(o['id'])+'/cancel','POST',{});before=int(sql(f'SELECT balance_cents FROM users WHERE id={uid}'));f=notification(ch['url'],type='alipay');notify(f);notify(f);assert int(sql(f'SELECT balance_cents FROM users WHERE id={uid}'))==before+1035
 top=u.call('/wallet/topup','POST',{'amount_cents':300,'idempotency':str(uuid.uuid4())})[0];assert top['number'].isdigit();ch=checkout(top);assert ch['fee_cents']==0;notify(notification(ch['url'],type='alipay'))
 passed('historical UUID payment references still settle; late switched-channel callback credits once; numeric topup orders stay fee-free')
 clear();gid=u.call('/subscription')[0]['grant']['id']
 got=a.call('/admin/users?plan_id='+str(pid)+'&page_size=20')[0];assert got['total']==1 and got['items'][0]['id']==uid
 assert all(v['id']!=uid for v in a.call('/admin/users?plan_id=0')[0]['items']);assert a.call('/admin/users?plan_id=999999')[0]['total']==0
 a.call('/admin/users?plan_id=-1',status=400)
 a.call('/admin/settings','PUT',a.call('/admin/settings')[0]|{'announcement':'filter fixture'})
 got=a.call('/admin/audit?action=site.settings&q=admin%40example.test&page_size=20')[0];assert got['total']>=1 and all(v['action']=='site.settings' for v in got['items'])
 assert a.call('/admin/audit?from=2099-01-01&to=2099-01-02')[0]['total']==0;a.call('/admin/audit?from=2026-10-30&to=2026-10-01',status=400)
 u.call('/admin/audit',status=403);u.call('/admin/users?plan_id=0',status=403)
 passed('server-side plan/no-plan and audit type/query/date filters retain pagination and administrator boundaries')
 sid=a.call('/admin/servers','POST',{'name':'复制测试服务器'})[0]['id']
 token=renew(a,sid)['token'];ah={'Authorization':'Bearer '+token}
 node={'name':'原始节点','server_id':sid,'address':'node.example.test','port':20443,'sni':'node.example.test','insecure':False,'padding':[],'cert_mode':'self_signed','cert_domain':'node.example.test','acme_email':'','certificate':'','private_key':'','enabled':True,'plan_ids':[pid]}
 nid=a.call('/admin/nodes','POST',node)[0]['id'];a.call('/admin/nodes','POST',node|{'copy_from':nid,'name':'冲突副本'},400)
 nid2=a.call('/admin/nodes','POST',node|{'copy_from':nid,'name':'节点副本','port':20444})[0]['id'];assert nid2!=nid
 a.call('/admin/nodes/'+str(nid2),'PUT',node|{'copy_from':nid,'port':20444},400);u.call('/admin/nodes','POST',node|{'copy_from':nid,'port':20445},403)
 # Convert a test certificate to uploaded mode, then exercise private-key reuse entirely server-side.
 sql(f"UPDATE nodes SET cert_mode='uploaded' WHERE id={nid}")
 cert=next(v['certificate'] for v in a.call('/admin/nodes')[0]['items'] if v['id']==nid)
 nid3=a.call('/admin/nodes','POST',node|{'copy_from':nid,'name':'上传证书副本','port':20445,'cert_mode':'uploaded','certificate':cert})[0]['id']
 assert sql(f"SELECT (a.certificate=b.certificate AND a.private_key<>'' AND b.private_key<>'') FROM nodes a,nodes b WHERE a.id={nid} AND b.id={nid3}")=='t'
 serialized=json.dumps(a.call('/admin/nodes')[0]);assert 'PRIVATE KEY' not in serialized and '"private_key"' not in serialized
 ss=node|{'protocol':'shadowsocks','sni':'','cert_mode':'none','cert_domain':'','ss_method':'2022-blake3-aes-128-gcm','ss_obfs':'http','ss_host':'www.example.test','transport':'tcp','port':20446,'name':'SS 原始'}
 ssid=a.call('/admin/nodes','POST',ss)[0]['id'];ssid2=a.call('/admin/nodes','POST',ss|{'copy_from':ssid,'port':20447,'name':'SS 副本'})[0]['id'];assert sql(f'SELECT a.ss_server_key<>b.ss_server_key FROM nodes a,nodes b WHERE a.id={ssid} AND b.id={ssid2}')=='t'
 passed('node copy keeps config/plan/certificate, validates port conflicts and admin access, never exposes private keys and generates independent SS server keys')
 d=a.call('/agent/config',headers=ah)[0];runid=str(uuid.uuid4())
 def report(up,down):a.call('/agent/heartbeat','POST',{'version':'fixture','core_version':'fixture','revision':d['revision'],'running':True,'error':'','usage':[{'run_id':runid,'grant_id':gid,'node_id':nid,'upload':up,'download':down,'multiplier_bps':10000}]},headers=ah)
 report(100,200);report(100,200);report(50,70)
 server=next(v for v in a.call('/admin/servers')[0]['items'] if v['id']==sid);assert (server['traffic_upload'],server['traffic_download'])==(100,200)
 report(150,270);server=next(v for v in a.call('/admin/servers')[0]['items'] if v['id']==sid);assert (server['traffic_upload'],server['traffic_download'])==(150,270)
 passed('server cumulative raw upload/download follows accepted counters without duplicate or out-of-order double counting')
 clear();settings=a.call('/admin/settings')[0]
 a.call('/admin/settings','PUT',settings|{'tos_url':'javascript:alert(1)'},400)
 a.call('/admin/settings','PUT',settings|{'tos_url':'https://name:secret@example.test/tos'},400)
 a.call('/admin/settings','PUT',settings|{'site_name':'补丁站点','tos_enabled':True,'tos_url':''})
 anon=Client();anon.call('/login','POST',{'email':'patch@example.test','password':pw},400)
 anon.call('/login/email/confirm','POST',{'email':'patch@example.test','code':'123456'},400)
 anon.call('/register','POST',{'email':'consent@example.test','name':'同意条款','password':pw},400)
 anon.call('/register','POST',{'email':'consent@example.test','name':'同意条款','password':pw,'tos_accepted':True},201)
 anon.call('/login','POST',{'email':'patch@example.test','password':pw,'tos_accepted':True})
 assert anon.call('/public')[0]['tos_enabled'];terms=anon.call('/terms')[0];assert terms['merchant']=='补丁站点' and len(terms['sections'])==12
 code='734891';digest=hashlib.sha256((env['ASTRIVA_DATA_KEY']+':email-login:patch@example.test:'+code).encode()).hexdigest()
 sql("UPDATE security_settings SET config=config||'{\"smtp_host\":\"smtp.example.invalid\",\"smtp_from\":\"mail@example.test\"}'::jsonb")
 sql(f"INSERT INTO email_logins(user_id,email,password_hash,code_hash,encrypted_code,delivered) SELECT id,email,password_hash,decode('{digest}','hex'),'',true FROM users WHERE id={uid}")
 email_client=Client();email_client.call('/login/email/confirm','POST',{'email':'patch@example.test','code':code,'tos_accepted':True});assert email_client.call('/me')[0]['user']['id']==uid
 sql("UPDATE security_settings SET config=config||'{\"smtp_host\":\"\",\"smtp_from\":\"\"}'::jsonb")
 a.call('/admin/settings','PUT',a.call('/admin/settings')[0]|{'tos_enabled':False});Client().login('patch@example.test',pw)
 passed('TOS settings reject unsafe URLs, all three authentication paths require explicit acceptance only when enabled, and built-in merchant name stays dynamic')
 clear()
 def ticket(subject):return u.call('/tickets/0','POST',{'subject':subject,'body':'需要帮助','priority':1})[0]['id']
 expired=ticket('三天无人回复');fresh=ticket('新近回复');open_ticket=ticket('用户继续回复');closed=ticket('已关闭')
 for tid in [expired,fresh,open_ticket]:a.call('/tickets/'+str(tid),'POST',{'body':'管理员回复'})
 u.call('/tickets/'+str(open_ticket),'POST',{'body':'用户继续提问'});u.call('/tickets/'+str(closed),'POST',{'body':'','close':True})
 sql(f"UPDATE tickets SET updated_at=now()-interval '73 hours' WHERE id IN({expired},{open_ticket},{closed}); UPDATE tickets SET updated_at=now()-interval '71 hours' WHERE id={fresh}")
 withdrawal=ticket('提现申请仍待审核')
 a.call('/tickets/'+str(withdrawal),'POST',{'body':'管理员已收到申请'})
 sql(f"INSERT INTO withdrawals(user_id,ticket_id,amount_cents,method,destination,chain,idempotency) VALUES({uid},{withdrawal},100,'alipay','fixture','',gen_random_uuid()); UPDATE tickets SET updated_at=now()-interval '73 hours' WHERE id={withdrawal}")
 restart();wait(lambda:sql(f'SELECT status FROM tickets WHERE id={expired}')=='closed')
 assert sql(f'SELECT status FROM tickets WHERE id={fresh}')=='answered' and sql(f'SELECT status FROM tickets WHERE id={open_ticket}')=='open'
 assert sql(f'SELECT status FROM tickets WHERE id={withdrawal}')=='answered'
 restart();assert sql(f"SELECT count(*) FROM audit_events WHERE action='ticket.auto_close' AND target_id={expired}")=='1'
 passed('answered tickets close at 72 hours; recent administrator answers and user replies stay open; repeated workers are idempotent')
 sql(f"UPDATE grants SET expires_at=now()+interval '12 hours' WHERE id={gid}; UPDATE users SET balance_cents=0 WHERE id={uid}; DELETE FROM rate_limits")
 pref=u.call('/auto-renewal')[0];u.call('/auto-renewal','PUT',{'enabled':True,'cycle':'monthly','version':pref['version']})
 restart();wait(lambda:sql(f'SELECT status FROM auto_renewals WHERE user_id={uid}')=='insufficient')
 assert '每 2 小时重试' in sql(f'SELECT message FROM auto_renewals WHERE user_id={uid}');delay=float(sql(f'SELECT extract(epoch from next_attempt_at-last_attempt_at) FROM auto_renewals WHERE user_id={uid}'));assert 7190<=delay<=7201,delay
 stamp=sql(f'SELECT last_attempt_at FROM auto_renewals WHERE user_id={uid}');restart();time.sleep(.3);assert stamp==sql(f'SELECT last_attempt_at FROM auto_renewals WHERE user_id={uid}')
 sql(f'UPDATE auto_renewals SET enabled=false WHERE user_id={uid}')
 passed('insufficient auto-renewal schedules next attempt two hours later and restart does not retry prematurely')
 if os.environ.get('ASTRIVA_PATCH_BROWSER'):
  a.call('/admin/settings','PUT',a.call('/admin/settings')[0]|{'tos_enabled':True})
  fixture=root/'patch-browser.json';fixture.write_text(json.dumps({'origin':origin,'admin_email':email,'admin_password':secret,'uid':uid,'plan':pid}));fixture.chmod(0o600)
  subprocess.run(['node','tests/patch-workflows-browser.mjs',str(fixture)],check=True)
 print('Patch workflow checks:',len(checks),'Artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
