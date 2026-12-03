#!/usr/bin/env python3
"""Automatic renewals: isolated *_test PostgreSQL, real workers and optional TLS mail capture."""
import runpy,pathlib,json,uuid,datetime,subprocess,os,time,socket,socketserver,ssl,threading,email,email.policy
base=runpy.run_path(str(pathlib.Path(__file__).with_name('proration.py')))
for key in ['sql','Client','state','start','root','scope','savecfg','edit','origin','passed']:globals()[key]=base[key]
# Reuse the reserved-recipient-only SMTP fixture without executing its integration suite.
source=pathlib.Path(__file__).with_name('tickets_mail.py').read_text()
exec(source[source.index('captured=[];smtp=None'):source.index('\ntry:\n state[')])
_capture_handle=SMTP.handle
def _safe_capture_handle(self):
 try:_capture_handle(self)
 except (BrokenPipeError,ConnectionResetError,ssl.SSLEOFError):pass
SMTP.handle=_safe_capture_handle
password='Auto-renew-test-password-2026'
def restart():
 if state.get('process') and state['process'].poll() is None:state['process'].terminate();state['process'].wait(timeout=10)
 start()
def wait_for(fn,seconds=10):
 end=time.monotonic()+seconds
 while time.monotonic()<end:
  if fn():return
  time.sleep(.15)
 raise AssertionError('Timed out waiting for renewal worker')
try:
 state['log']=(root/'auto-renewal-server.log').open('w');start();sql('DELETE FROM rate_limits');a=Client();a.login(scope['email'],scope['secret']);savecfg(a,email_verification=False,invite_required=False,email_whitelist=[],image_captcha_enabled=False,turnstile_enabled=False,smtp_host='')
 if os.environ.get('ASTRIVA_TEST_SMTP_NAME'):
  name=os.environ['ASTRIVA_TEST_SMTP_NAME'];assert socket.gethostbyname(name)=='127.0.0.1';smtp=TLSServer(('127.0.0.1',0),SMTP);smtp.context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);smtp.context.load_cert_chain(os.environ['ASTRIVA_TEST_SMTP_CERT'],os.environ['ASTRIVA_TEST_SMTP_KEY']);threading.Thread(target=smtp.serve_forever,daemon=True).start();savecfg(a,smtp_host=name,smtp_port=smtp.server_address[1],smtp_security='tls',smtp_username='',smtp_from='noreply@example.test')
 c=Client();uid=c.call('/register','POST',{'email':'auto-renew@example.test','name':'自动续费测试','password':password},201)[0]['user']['id'];c.login('auto-renew@example.test',password)
 other=Client();other.call('/register','POST',{'email':'auto-other@example.test','name':'另一账户','password':password},201);other.login('auto-other@example.test',password)
 def setting(enabled=True,cycle='monthly',status=200):
  d=c.call('/auto-renewal')[0];return c.call('/auto-renewal','PUT',{'enabled':enabled,'cycle':cycle,'version':d['version']},status)[0]
 assert c.call('/auto-renewal')[0]['enabled'] is False;setting(status=400)
 pid=a.call('/admin/plans','POST',{'name':'自动续费套餐','description':'测试','price_cents':1000,'duration_days':30,'traffic_bytes':1000000,'enabled':True,'listed':True,'prices':{'monthly':1000,'quarterly':2500}})[0]['id']
 def fund(cents):a.call('/admin/users/'+str(uid),'PUT',edit(a,uid,balance_cents=cents))
 def seed(balance=3000,hours=12):
  sql(f"UPDATE auto_renewals SET enabled=false WHERE user_id={uid}; DELETE FROM rate_limits")
  for o in c.call('/orders')[0]['items']:
   if o['status']=='pending':c.call('/orders/'+str(o['id'])+'/cancel','POST',{})
  gid=a.call('/admin/grants','POST',{'user_id':uid,'plan_id':pid})[0]['id'];sql(f"UPDATE grants SET expires_at=now()+interval '{hours} hours',next_reset_at=now()+interval '20 days',upload=12345,download=67890 WHERE id={gid}");fund(balance);return gid
 def status():return c.call('/auto-renewal')[0]['status']
 def run(expected):restart();wait_for(lambda:status()==expected)
 def count():return int(sql(f"SELECT count(*) FROM orders WHERE user_id={uid} AND auto_renew"))
 def force():sql(f"UPDATE auto_renewals SET next_attempt_at=now() WHERE user_id={uid}")
 gid=seed();d=setting();assert d['enabled'];c.call('/auto-renewal','PUT',{'enabled':False,'cycle':'monthly','version':0},400);assert other.call('/auto-renewal')[0]['enabled'] is False
 before=c.call('/subscription')[0]['grant'];run('renewed');after=c.call('/subscription')[0]['grant'];assert after['expires_at']>before['expires_at'];assert (after['id'],after['upload'],after['download'],after['reset_anchor'],after['next_reset_at'])==(before['id'],before['upload'],before['download'],before['reset_anchor'],before['next_reset_at']);assert c.call('/wallet')[0]['balance_cents']==2000
 orders=c.call('/orders')[0]['items'];o=next(o for o in orders if o['auto_renew']);assert o['kind']=='renew' and o['status']=='paid' and o['fee_cents']==0 and o['amount_cents']==1000 and o['balance_cents']==1000 and o['external_cents']==0
 assert sql(f"SELECT count(*) FROM balance_ledger WHERE order_id={o['id']} AND kind='purchase'")=='1';assert sql(f"SELECT count(*) FROM mail_jobs WHERE dedupe='auto-renew-success-{o['id']}'")=='1';restart();assert count()==1
 passed('automatic renewal is opt-in and owner-scoped; successful debit/order/expiry/outbox are atomic, fee-free, restart-idempotent and preserve traffic/reset anchor')
 gid=seed(500);setting();n=count();run('insufficient');assert count()==n and c.call('/wallet')[0]['balance_cents']==500 and not any(o['status']=='pending' for o in c.call('/orders')[0]['items']);assert c.call('/auto-renewal')[0]['shortfall_cents']==500
 prefix=f'auto-renew-{uid}-{pid}-';mail_before=int(sql(f"SELECT count(*) FROM mail_jobs WHERE dedupe LIKE '{prefix}%'"));force();run('insufficient');assert int(sql(f"SELECT count(*) FROM mail_jobs WHERE dedupe LIKE '{prefix}%'"))==mail_before
 fund(1000);force();run('renewed');assert count()==n+1 and c.call('/wallet')[0]['balance_cents']==0
 passed('insufficient balance creates no orders/debits, shows exact shortfall, deduplicates warning mail and retries successfully after topup with exact balance')
 gid=seed(hours=48);setting();n=count();run('waiting');assert count()==n;setting(False);sql(f"UPDATE grants SET expires_at=now()+interval '1 hour' WHERE id={gid}");restart();assert count()==n
 gid=seed();setting(status=400,cycle='yearly');setting();setting(False);restart();assert count()==n
 gid=seed();setting();sql(f"UPDATE grants SET expires_at=now()-interval '1 second' WHERE id={gid}");restart();wait_for(lambda:c.call('/subscription')[0]['grant'] is None);assert count()==n and c.call('/wallet')[0]['balance_cents']==3000
 passed('no early charge outside 24-hour window; disabling stops renewal, unsupported cycle rejected, expired packages never auto-repurchase')
 gid=seed();manual=c.call('/orders','POST',{'plan_id':pid,'cycle':'monthly','idempotency':str(uuid.uuid4())})[0];setting();run('pending_order');assert count()==n and c.call('/wallet')[0]['balance_cents']==3000;c.call('/orders/'+str(manual['id'])+'/cancel','POST',{});force();run('renewed');assert count()==n+1
 gid=seed();setting(cycle='quarterly');run('renewed');o=next(o for o in c.call('/orders')[0]['items'] if o['auto_renew']);assert o['months']==3 and o['amount_cents']==2500 and c.call('/wallet')[0]['balance_cents']==500
 # Existing long-term discounts apply without claiming another coupon slot.
 now=datetime.datetime.now(datetime.timezone.utc);a.call('/admin/coupons/0','PUT',{'code':'AUTOLONG','name':'续费优惠','kind':'renewal_recurring','discount_bps':2000,'plan_ids':[pid],'max_uses':1,'per_user':1,'starts_at':(now-datetime.timedelta(days=1)).isoformat(),'expires_at':(now+datetime.timedelta(days=1)).isoformat(),'enabled':True});cid=next(v['id'] for v in a.call('/admin/coupons')[0]['items'] if v['code']=='AUTOLONG')
 gid=seed(800);sql(f"UPDATE grants SET coupon_id={cid} WHERE id={gid}");setting();assert c.call('/auto-renewal')[0]['amount_cents']==800;run('renewed');o=next(o for o in c.call('/orders')[0]['items'] if o['auto_renew']);assert o['amount_cents']==800 and not o['coupon_uses_slot'] and c.call('/wallet')[0]['balance_cents']==0
 passed('pending manual orders block automatic debit, cancel permits retry; selected quarterly cycle and inherited long-term discount use shared billing rules')
 # An unlisted plan remains renewable; disabled plans cannot be charged.
 def update_plan(**changes):
  p=next(v for v in a.call('/admin/plans')[0]['items'] if v['id']==pid);b={k:p[k] for k in ['name','description','price_cents','duration_days','traffic_bytes','enabled','listed','prices','version','device_limit']};a.call('/admin/plans/'+str(pid),'PUT',b|changes)
 for listed in (True,False):
  gid=seed(hours=48);setting();order=c.call('/orders','POST',{'plan_id':pid,'cycle':'monthly','idempotency':str(uuid.uuid4())})[0]
  update_plan(listed=listed,renewals_paused=True)
  assert sql(f"SELECT status FROM orders WHERE id={order['id']}")=='cancelled'
  before=count();expiry=sql(f"SELECT expires_at FROM grants WHERE id={gid}")
  c.call('/orders/quote','POST',{'plan_id':pid,'cycle':'quarterly'},400)
  c.call('/orders/'+str(order['id'])+'/pay','POST',{},400)
  run('paused');assert count()==before and c.call('/wallet')[0]['balance_cents']==3000
  assert sql(f"SELECT expires_at FROM grants WHERE id={gid}")==expiry
  update_plan(renewals_paused=False);c.call('/orders/quote','POST',{'plan_id':pid,'cycle':'monthly'})
 gid=seed();setting();update_plan(listed=False);run('renewed');n=count()
 gid=seed();setting();update_plan(enabled=False);run('unavailable');assert count()==n and c.call('/wallet')[0]['balance_cents']==3000;update_plan(enabled=True)
 gid=seed(0);update_plan(prices={'monthly':0,'quarterly':2500});setting();run('renewed');assert c.call('/wallet')[0]['balance_cents']==0;assert next(o for o in c.call('/orders')[0]['items'] if o['auto_renew'])['amount_cents']==0;update_plan(prices={'monthly':1000,'quarterly':2500})
 # Two live panel processes share the billing lock and can only renew once.
 gid=seed();setting();n=count();second=None
 try:
  binary=str(pathlib.Path(__import__('sys').argv[1]).resolve());second=subprocess.Popen([binary,'serve','--listen','127.0.0.1:18222','--origin','http://127.0.0.1:18222'],env=state['env'],stdout=state['log'],stderr=state['log']);run('renewed');time.sleep(.4);assert count()==n+1 and c.call('/wallet')[0]['balance_cents']==2000
 finally:
  if second:second.terminate();second.wait(timeout=10)
 passed('unlisted plans can renew, disabled plans cannot; concurrent panel workers create exactly one successful renewal and balance debit')
 # Mail transport failure cannot undo a paid renewal; the same outbox row is retried.
 if smtp:
  savecfg(a,smtp_port=1);gid=seed();setting();run('renewed');oid=c.call('/auto-renewal')[0]['last_order_id'];restart();wait_for(lambda:int(sql(f"SELECT attempts FROM mail_jobs WHERE dedupe='auto-renew-success-{oid}'"))>0);assert c.call('/wallet')[0]['balance_cents']==2000
  savecfg(a,smtp_port=smtp.server_address[1]);sql("UPDATE mail_jobs SET next_at=now(),status='pending',attempts=0 WHERE status<>'sent'");restart();wait_for(lambda:any('自动续费成功' in str(m['Subject']) for _,m in captured),40);wait_for(lambda:any('自动续费需要处理' in str(m['Subject']) for _,m in captured),40)
  wait_for(lambda:sql(f"SELECT status FROM mail_jobs WHERE dedupe='auto-renew-success-{oid}'")=='sent',40)
  for recipients,m in captured:
   assert all(x.endswith(('.test','.invalid')) for x in recipients)
   if '自动续费' in str(m['Subject']):assert m.get_body(preferencelist=('html',)) and m.get_body(preferencelist=('plain',))
  passed('real TLS SMTP delivers success and insufficient-balance HTML/text mail; SMTP failure leaves payment committed and outbox retryable')
 gid=seed(500);setting(False);update_plan(listed=True)
 fixture=root/'auto-renewal-browser.json';fixture.write_text(json.dumps({'origin':origin,'user':'auto-renew@example.test','password':password,'output':str(root),'uid':uid,'test_env':os.environ['ASTRIVA_TEST_ENV']}));fixture.chmod(0o600)
 subprocess.run(['node',str(pathlib.Path(__file__).with_name('auto-renewal-browser.mjs')),str(fixture)],check=True,env=os.environ)
 print('Auto-renewal artifacts:',root,flush=True)
finally:
 if state.get('process') and state['process'].poll() is None:state['process'].terminate();state['process'].wait(timeout=10)
 if smtp:smtp.shutdown();smtp.server_close()
