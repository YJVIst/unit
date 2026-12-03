#!/usr/bin/env python3
"""Real isolated PostgreSQL/HTTP, local Telegram protocol peer and TLS SMTP capture.
No real Telegram account or non-reserved mailbox is contacted.
"""
import runpy,pathlib,json,time,os,socket,socketserver,ssl,threading,email,email.policy,concurrent.futures,re,subprocess,http.server,urllib.request,urllib.error,urllib.parse,uuid
base=runpy.run_path(str(pathlib.Path(__file__).with_name('email_login.py')))
for key in ['sql','Client','state','start','root','scope','savecfg','edit','origin','passed']:globals()[key]=base[key]
source=pathlib.Path(__file__).with_name('tickets_mail.py').read_text();exec(source[source.index('captured=[];smtp=None'):source.index('\ntry:\n state[')])
messages=[];settings={};counter=0;fail_send=False
class Bot(http.server.BaseHTTPRequestHandler):
 def do_POST(self):
  global counter
  assert self.client_address[0]=='127.0.0.1'
  b=json.loads(self.rfile.read(int(self.headers['Content-Length'])));method=self.path.rsplit('/',1)[-1];result=True
  if method=='getMe':result={'id':9001,'is_bot':True,'username':'astriva_test_bot'}
  elif method=='setWebhook':settings.update(b)
  elif method=='deleteWebhook':settings.clear()
  elif method=='sendMessage':
   if fail_send:self.send_response(200);self.end_headers();self.wfile.write(b'{"ok":false}');return
   counter+=1;result={'message_id':counter};messages.append(b|result)
  else:raise AssertionError(method)
  data=json.dumps({'ok':True,'result':result}).encode();self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(data)));self.end_headers();self.wfile.write(data)
 def log_message(self,*a):pass
bot=http.server.ThreadingHTTPServer(('127.0.0.1',0),Bot);threading.Thread(target=bot.serve_forever,daemon=True).start()
def wait_for(fn,seconds=45):
 end=time.monotonic()+seconds
 while time.monotonic()<end:
  value=fn()
  if value:return value
  time.sleep(.1)
 raise AssertionError('Timed out waiting for test state')
def hook(update,chat,text,reply=None,status=200,secret=None,kind='private'):
 body={'update_id':update,'message':{'message_id':update,'chat':{'id':chat,'type':kind},'from':{'id':chat,'username':'user_'+str(chat)},'text':text}}
 if reply:body['message']['reply_to_message']={'message_id':reply}
 req=urllib.request.Request(origin+urllib.parse.urlsplit(settings['url']).path,data=json.dumps(body).encode(),headers={'Content-Type':'application/json','X-Telegram-Bot-Api-Secret-Token':secret if secret is not None else settings['secret_token']})
 try:r=urllib.request.urlopen(req,timeout=15)
 except urllib.error.HTTPError as e:r=e
 assert r.status==status,(r.status,r.read()[:100])
 return r
try:
 state['env']['ASTRIVA_TELEGRAM_TEST_API']='http://127.0.0.1:'+str(bot.server_port)
 state['log']=(root/'telegram-server.log').open('w');start();sql('DELETE FROM rate_limits');a=Client();a.login(scope['email'],scope['secret']);aid=a.call('/me')[0]['user']['id'];savecfg(a,smtp_host='',email_verification=False,invite_required=False,email_whitelist=[],disallow_alias=False,turnstile_enabled=False,image_captcha_enabled=False)
 pw='Telegram-fixture-password-2026';u=Client();uid=u.call('/register','POST',{'email':'telegram@example.test','name':'Telegram测试','password':pw},201)[0]['user']['id'];u.login('telegram@example.test',pw);other=Client();oid=other.call('/register','POST',{'email':'telegram-other@example.test','name':'其他账户','password':pw},201)[0]['user']['id'];other.login('telegram-other@example.test',pw)
 cfg=a.call('/admin/telegram')[0];u.call('/admin/telegram',status=403)
 payload=dict(enabled=True,guide=True,token='9001:only_for_local_protocol_test_123456789',base_url='https://panel.example.test',version=cfg['version'])
 a.call('/admin/telegram','PUT',payload|{'base_url':'http://panel.example.test'},400)
 cfg=a.call('/admin/telegram','PUT',payload)[0];assert cfg['has_token'] and cfg['username']=='astriva_test_bot' and 'token' not in cfg
 assert sql("SELECT token LIKE 'v1:%' AND hook_secret LIKE 'v1:%' FROM telegram_settings")=='t';assert settings['allowed_updates']==['message']
 a.call('/admin/telegram','PUT',payload,400)
 hook(1,101,'/start anything',status=401,secret='wrong')
 assert sql('SELECT count(*) FROM telegram_updates')=='0'
 key=u.call('/telegram/bind-key','POST',{})[0]['key'];assert len(key)==64 and sql(f"SELECT encode(token_hash,'hex') FROM telegram_bind_keys WHERE user_id={uid}")!=key
 hook(2,101,'/start '+key,kind='group');assert u.call('/telegram/me')[0]['binding'] is None
 hook(3,101,'/start '+key);binding=u.call('/telegram/me')[0]['binding'];assert binding['telegram_id']==101 and binding['username']=='user_101'
 hook(3,101,'/start '+key);hook(4,102,'/start '+key);u.call('/telegram/bind-key','POST',{},400)
 otherkey=other.call('/telegram/bind-key','POST',{})[0]['key'];hook(5,101,'/start '+otherkey);assert other.call('/telegram/me')[0]['binding'] is None
 expired=other.call('/telegram/bind-key','POST',{})[0]['key'];sql(f"UPDATE telegram_bind_keys SET expires_at=now()-interval '1 second' WHERE user_id={oid}");hook(6,102,'/start '+expired);assert other.call('/telegram/me')[0]['binding'] is None
 key=a.call('/telegram/bind-key','POST',{})[0]['key'];hook(7,201,'/start '+key);assert a.call('/telegram/me')[0]['binding']['telegram_id']==201
 passed('Telegram config secret encryption, redacted reads, stale-version conflicts, webhook secret, private chats, hashed expiring one-use binding and identity uniqueness')
 tid=u.call('/tickets/0','POST',{'subject':'Telegram工单','body':'用户测试问题','priority':2})[0]['id']
 message=wait_for(lambda:next((m for m in messages if m['chat_id']==201 and f'工单 #{tid}' in m['text']),None));mid=message['message_id']
 with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:list(pool.map(lambda _:hook(20,201,'来自 Telegram 的回复',mid),range(2)))
 assert sql(f"SELECT count(*) FROM ticket_messages WHERE ticket_id={tid} AND body='来自 Telegram 的回复'")=='1'
 assert u.call('/tickets/'+str(tid))[0]['ticket']['status']=='answered'
 hook(21,101,'用户不能越权回复',mid);assert sql(f"SELECT count(*) FROM ticket_messages WHERE ticket_id={tid}")=='2'
 u.call('/tickets/'+str(tid),'POST',{'body':'','close':True});hook(22,201,'关闭后不能回复',mid);assert sql(f"SELECT count(*) FROM ticket_messages WHERE ticket_id={tid}")=='2'
 wait_for(lambda:any(m['chat_id']==101 and '来自 Telegram 的回复' in m['text'] for m in messages))
 u.login('telegram@example.test',pw);wait_for(lambda:any(m['chat_id']==101 and '账户登录提醒' in m['text'] for m in messages))
 a.call('/admin/mail-notice','POST',{'message':'Telegram站点测试通知','idempotency':str(__import__('uuid').uuid4())});wait_for(lambda:any(m['chat_id']==101 and 'Telegram站点测试通知' in m['text'] for m in messages))
 pid=a.call('/admin/plans','POST',dict(name='Telegram套餐',description='',price_cents=1000,duration_days=30,traffic_bytes=1073741824,enabled=True,listed=True,prices={'monthly':1000},device_limit=0))[0]['id']
 a.call('/admin/users/'+str(uid),'PUT',edit(a,uid,balance_cents=10000));order=u.call('/orders','POST',dict(plan_id=pid,cycle='monthly',idempotency=str(uuid.uuid4())))[0];u.call('/orders/'+str(order['id'])+'/pay','POST',{})
 wait_for(lambda:any(m['chat_id']==101 and '购买成功' in m['text'] for m in messages));wait_for(lambda:any(m['chat_id']==201 and '用户订单支付成功' in m['text'] for m in messages))
 grant=u.call('/subscription')[0]['grant']['id'];sql(f"UPDATE grants SET expires_at=now()+interval '2 days',upload=quota_bytes*9/10 WHERE id={grant}")
 state['process'].terminate();state['process'].wait(timeout=10);start()
 wait_for(lambda:any(m['chat_id']==101 and '套餐即将到期' in m['text'] for m in messages));wait_for(lambda:any(m['chat_id']==101 and '流量提醒' in m['text'] for m in messages))
 # Auto-renewal success and insufficient-balance notices use the same transactional Telegram outbox.
 pref=u.call('/auto-renewal')[0];u.call('/auto-renewal','PUT',{'enabled':True,'cycle':'monthly','version':pref['version']});sql(f"UPDATE grants SET expires_at=now()+interval '12 hours' WHERE id={grant}")
 state['process'].terminate();state['process'].wait(timeout=10);start();wait_for(lambda:any(m['chat_id']==101 and '自动续费成功' in m['text'] for m in messages))
 a.call('/admin/users/'+str(uid),'PUT',edit(a,uid,balance_cents=0));sql(f"UPDATE grants SET expires_at=now()+interval '12 hours' WHERE id={grant}; UPDATE auto_renewals SET next_attempt_at=now() WHERE user_id={uid}")
 state['process'].terminate();state['process'].wait(timeout=10);start();wait_for(lambda:any(m['chat_id']==101 and '自动续费提醒' in m['text'] for m in messages))
 pref=u.call('/auto-renewal')[0];u.call('/auto-renewal','PUT',{'enabled':False,'cycle':'monthly','version':pref['version']})
 sql(f"UPDATE grants SET expires_at=now()-interval '1 second' WHERE id={grant}");u.call('/subscription')
 wait_for(lambda:any(m['chat_id']==101 and '套餐已到期' in m['text'] for m in messages))
 passed('real HTTP Bot API delivery: user/admin tickets, duplicate-update concurrency, ownership, closed tickets, login, site notice, purchase, expiry and traffic')
 # Rate-limited purpose-bound email unbinding, using genuine TLS SMTP to reserved recipient.
 name=os.environ['ASTRIVA_TEST_SMTP_NAME'];assert socket.gethostbyname(name)=='127.0.0.1';smtp=TLSServer(('127.0.0.1',0),SMTP);smtp.context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);smtp.context.load_cert_chain(os.environ['ASTRIVA_TEST_SMTP_CERT'],os.environ['ASTRIVA_TEST_SMTP_KEY']);threading.Thread(target=smtp.serve_forever,daemon=True).start();savecfg(a,smtp_host=name,smtp_port=smtp.server_address[1],smtp_security='tls',smtp_username='',smtp_from='noreply@example.test')
 u.call('/telegram/unlink/request','POST',{});u.call('/telegram/unlink/request','POST',{},429)
 def unlinkcode():
  for recipients,m in captured:
   if 'telegram@example.test' in recipients and 'Telegram 解绑验证码' in str(m['Subject']):
    return re.search(r'(?m)^([0-9]{6})\s*$',m.get_body(preferencelist=('plain',)).get_content()).group(1)
 code=wait_for(unlinkcode);u.call('/telegram/unlink','POST',{'code':'000000' if code!='000000' else '111111'},400)
 fail_send=True;sql(f"INSERT INTO telegram_jobs(user_id,bot_id,telegram_id,body,dedupe) VALUES({uid},9001,101,'must cancel','unlink-test')")
 u.call('/telegram/unlink','POST',{'code':code});u.call('/telegram/unlink','POST',{'code':code},400);assert u.call('/telegram/me')[0]['binding'] is None
 assert sql("SELECT status FROM telegram_jobs WHERE dedupe='unlink-test'")=='cancelled';fail_send=False
 key=u.call('/telegram/bind-key','POST',{})[0]['key'];hook(30,103,'/start '+key);assert u.call('/telegram/me')[0]['binding']['telegram_id']==103
 savecfg(a,smtp_host='')
 passed('real TLS email delivery, unlink rate limits, wrong/replayed codes, pending notification cancellation and binding a replacement Telegram account')
 # Alias lifecycle and request-origin safety. Positive network probe is separately tested on actual HTTPS development aliases.
 rows=a.call('/admin/domains')[0];assert rows['primary']==origin
 for name in ['http://example.com','https://user@example.com','https://example.com/path','127.0.0.1','example.com:8443']:
  a.call('/admin/domains','POST',{'origin':name},400)
 row=a.call('/admin/domains','POST',{'origin':'Alias.Example.test/'})[0]['domains'][0];did=row['id'];assert row['origin']=='https://alias.example.test' and not row['enabled']
 a.call('/admin/domains','POST',{'origin':'alias.example.test'},400);a.call('/admin/domains/'+str(did),'PUT',{'enabled':True},400)
 a.call(f'/admin/domains/{did}/links','PUT',{},400)
 a.call('/profile','PATCH',{'name':'No'},403,{'Origin':row['origin']})
 # Simulate completed trusted transport check, then exercise actual middleware/session/CSRF boundaries.
 sql(f"UPDATE site_domains SET dns_ok=true,https_ok=true,checked_at=now() WHERE id={did}");a.call('/admin/domains/'+str(did),'PUT',{'enabled':True})
 assert a.call(f'/admin/domains/{did}/links','PUT',{})[0]['domains'][0]['for_links']
 preview={'subject':'Link','body':'{{url}}','enabled':True}
 assert row['origin']+'/app' in a.call('/admin/mail-templates/notice/preview','POST',preview)[0]['text']
 a.call('/profile','PATCH',{'name':'Alias admin'},headers={'Origin':row['origin']});a.call('/profile','PATCH',{'name':'No'},403,{'Origin':'https://evil.example.test'})
 a.call('/profile','PATCH',{'name':'No'},403,{'Origin':row['origin'],'X-CSRF-Token':'wrong'})
 a.call('/admin/domains/'+str(did),'PUT',{'enabled':False});a.call('/profile','PATCH',{'name':'No'},403,{'Origin':row['origin']});a.call('/admin/domains/'+str(did),'DELETE')
 assert origin+'/app' in a.call('/admin/mail-templates/notice/preview','POST',preview)[0]['text']
 proof=Client().call('/domain-probe?nonce='+'a'*64)[0];assert len(proof['proof'])==64;Client().call('/domain-probe?nonce=no',status=400)
 passed('domain normalization, duplicate rejection, verification prerequisite, enabled-origin writes with CSRF, revocation and keyed instance proof')
 # SQL-backed pagination counts and boundary validation, independent of current fixture row count.
 for path in ['/admin/users','/admin/audit','/admin/orders','/tickets']:
  for size in [20,50,100,200,500]:
   v=a.call(path+'?page_size='+str(size))[0];assert v['page_size']==size and len(v['items'])<=size,(path,size)
  a.call(path+'?page_size=501',status=400)
 stats=a.call('/admin/stats')[0];assert stats['pending_tickets']==int(sql("SELECT count(*) FROM tickets WHERE status='open'"));assert stats['total']==int(sql('SELECT count(*) FROM users WHERE deleted_at IS NULL'))
 assert stats['month_traffic']==int(sql("SELECT coalesce(sum(upload+download),0) FROM daily_usage WHERE day>=date_trunc('month',now() AT TIME ZONE 'Asia/Hong_Kong')::date"))
 assert len(stats['trend'])==7 and all(x['count']>=0 for x in stats['trend'])
 passed('20/50/100/200/500 server pagination validation and overview ticket/user/monthly raw-traffic aggregates')
 fixture=root/'telegram-browser.json';fixture.write_text(json.dumps({'origin':origin,'test_env':os.environ['ASTRIVA_TEST_ENV'],'admin_email':scope['email'],'admin_password':scope['secret'],'email':'telegram@example.test','password':pw,'output':str(root)}));fixture.chmod(0o600)
 subprocess.run(['node',str(pathlib.Path(__file__).with_name('telegram-domains-browser.mjs')),str(fixture)],check=True,env=state['env'])
 print('Telegram/domain artifacts:',root,flush=True)
finally:
 if state.get('process'):state['process'].terminate();state['process'].wait(timeout=10)
 bot.shutdown()
 if smtp:smtp.shutdown()
