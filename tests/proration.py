#!/usr/bin/env python3
"""Plan-change accounting against an isolated *_test PostgreSQL database."""
import runpy,pathlib,json,uuid,datetime,concurrent.futures,subprocess,os,time,urllib.parse
base=runpy.run_path(str(pathlib.Path(__file__).with_name('payments_captcha.py')))
for key in ['sql','Client','state','start','root','scope','savecfg','edit','origin','passed']:globals()[key]=base[key]
n=base['n'];password='Proration-test-password-2026'
def clear():sql('DELETE FROM rate_limits')
try:
 state['log']=(root/'proration-server.log').open('w');start();clear();a=Client();a.login(scope['email'],scope['secret']);savecfg(a,image_captcha_enabled=False,turnstile_enabled=False,email_verification=False,invite_required=False,email_whitelist=[])
 c=Client();uid=c.call('/register','POST',{'email':'proration@example.test','name':'折抵测试','password':password},201)[0]['user']['id'];c.login('proration@example.test',password)
 def plan(name,price):return a.call('/admin/plans','POST',{'name':name,'description':'按月提供流量\n支持套餐折抵','price_cents':price,'duration_days':30,'traffic_bytes':1000000,'enabled':True,'listed':True,'prices':{'monthly':price,'reset':1000}})[0]['id']
 old=plan('原折抵套餐',10000);new=plan('新折抵套餐',20000);cheap=plan('折抵零元套餐',1000)
 def setting(enabled):
  r=a.call('/operation-settings')[0];a.call('/operation-settings','PUT',{'config':r['config']|{'proration':enabled},'version':r['version']})
 setting(True)
 def cancel_pending():
  for o in c.call('/orders')[0]['items']:
   if o['status']=='pending':c.call('/orders/'+str(o['id'])+'/cancel','POST',{})
 def fund(amount):a.call('/admin/users/'+str(uid),'PUT',edit(a,uid,balance_cents=amount))
 def seed(principal=10000,used=250000):
  clear();cancel_pending();gid=a.call('/admin/grants','POST',{'user_id':uid,'plan_id':old})[0]['id'];sql(f"UPDATE grants SET credit_cents={principal},credit_start=now()-interval '15 days',credit_end=now()+interval '15 days',expires_at=now()+interval '15 days',upload={used},download=0 WHERE id={gid}");fund(100000);return gid
 def quote(pid=new,coupon=''):return c.call('/orders/quote','POST',{'plan_id':pid,'cycle':'monthly','coupon':coupon})[0]
 def order(pid=new,coupon='',key=None,**extra):
  clear();return c.call('/orders','POST',{'plan_id':pid,'cycle':'monthly','coupon':coupon,'idempotency':key or str(uuid.uuid4())}|extra)[0]
 def pay(o,status=200):return c.call('/orders/'+str(o['id'])+'/pay','POST',{},status)[0]
 def row(o):return next(v for v in c.call('/orders')[0]['items'] if v['id']==o['id'])
 gid=seed();q=quote();assert 3748<=q['credit_cents']<=3750 and q['amount_cents']==20000-q['credit_cents'];assert q['proration']['basis']['principal_cents']==10000 and q['proration']['source_plan']=='原折抵套餐'
 c.call('/orders','POST',{'plan_id':new,'cycle':'monthly','idempotency':str(uuid.uuid4()),'expected_amount_cents':q['amount_cents']+100},400);assert not any(o['status']=='pending' for o in c.call('/orders')[0]['items'])
 setting(False);assert quote()['credit_cents']==0;setting(True)
 for principal,used in [(0,0),(10000,1000000),(10000,2000000)]:seed(principal,used);assert quote()['credit_cents']==0
 gid=seed();full=quote()['credit_cents'];sql(f"UPDATE grants SET expires_at=now()+interval '5 days' WHERE id={gid}");assert 1200<quote()['credit_cents']<full/2
 sql(f"UPDATE grants SET expires_at=now()-interval '1 second' WHERE id={gid}");assert quote()['kind']=='new' and quote()['credit_cents']==0
 passed('proration switch, half-life and traffic math, gift/exhausted/expired zero value, shortened-expiry cap and stale preview rejection')
 gid=seed();o=order(cheap);assert o['amount_cents']==0 and o['credit_cents']==1000 and o['proration_snapshot']['capped'];fund(0);answer=c.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':0,'use_balance':False,'expected_external_cents':0})[0];assert answer['paid'];g=c.call('/subscription')[0]['grant'];assert g['plan_id']==cheap and g['upload']==0 and g['download']==0 and g['credit_cents']==1000 and c.call('/wallet')[0]['balance_cents']==0
 pay(o);assert sql(f"SELECT count(*) FROM balance_ledger WHERE order_id={o['id']} AND kind='purchase'")=='1'
 assert quote()['credit_cents']<=1000
 gid=seed();key=str(uuid.uuid4());o=order(key=key);assert order(key=key)['id']==o['id'];c.call('/orders','POST',{'plan_id':new,'cycle':'monthly','idempotency':key,'coupon':'DIFFERENT'},400);setting(False);before=c.call('/wallet')[0]['balance_cents'];pay(o);g=c.call('/subscription')[0]['grant'];assert g['plan_id']==new and g['upload']==0 and g['credit_cents']==20000 and before-c.call('/wallet')[0]['balance_cents']==o['amount_cents'];assert g['reset_anchor']!=o['proration_snapshot']['basis']['start'];setting(True)
 passed('zero-pay plan change needs no gateway or balance, caps without cash refund, no value creation, idempotent fulfillment and saved proration terms survive switch changes')
 # Coupon first, plan credit second, fee third, balance last.
 now=datetime.datetime.now(datetime.timezone.utc);coupon={'code':'PRORATE20','name':'折抵优惠','kind':'recurring','discount_bps':2000,'plan_ids':[new],'max_uses':100,'per_user':100,'starts_at':(now-datetime.timedelta(days=1)).isoformat(),'expires_at':(now+datetime.timedelta(days=30)).isoformat(),'enabled':True};a.call('/admin/coupons/0','PUT',coupon)
 method={'name':'折抵支付','type':'alipay','gateway':'https://merchant.example.test/submit.php','pid':'12345','secret':'proration-fixture-key','enabled':True,'fee_bps':300,'version':0};a.call('/admin/payment-methods/0','PUT',method);mid=next(m['id'] for m in a.call('/payment-methods')[0]['items'] if m['name']==method['name'])
 def checkout(o,held=1000):
  fund(held);fee=(o['amount_cents']*300+5000)//10000;return c.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':mid,'use_balance':True,'expected_external_cents':o['amount_cents']-held+fee})[0]
 def notify(ch):n['notify'](n['notification'](ch['url'],key='proration-fixture-key'))
 gid=seed();o=order(coupon='PRORATE20');assert o['discount_cents']==4000 and o['amount_cents']==16000-o['credit_cents'];ch=checkout(o);notify(ch);notify(ch);assert row(o)['status']=='paid' and c.call('/subscription')[0]['grant']['credit_cents']==16000 and c.call('/wallet')[0]['balance_cents']==0
 gid=seed();o=order();ch=checkout(o);sql(f"UPDATE grants SET upload=900000 WHERE id={gid}");notify(ch);notify(ch);assert row(o)['status']=='cancelled' and row(o)['payment_status']=='credited' and row(o)['cancel_reason'];assert c.call('/wallet')[0]['balance_cents']==1000+ch['external_cents'];assert c.call('/subscription')[0]['grant']['id']==gid
 gid=seed();o=order();ch=checkout(o);sql(f"UPDATE grants SET upload=1000000 WHERE id={gid}");c.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':mid,'use_balance':True,'expected_external_cents':ch['external_cents']},400);assert row(o)['status']=='cancelled' and c.call('/wallet')[0]['balance_cents']==1000;notify(ch);assert c.call('/wallet')[0]['balance_cents']==1000+ch['external_cents']
 passed('coupon/credit/fee/balance order, principal excludes fee, invalidated pending payments release funds and signed late callbacks credit exactly once')
 gid=seed();o=order();sql(f"UPDATE grants SET quota_bytes=2000000 WHERE id={gid}");pay(o,400);assert row(o)['status']=='cancelled' and c.call('/subscription')[0]['grant']['id']==gid
 gid=seed();o=order();sql(f"UPDATE orders SET expires_at=now()-interval '1 second' WHERE id={o['id']}");a.call('/admin/orders/'+str(o['id'])+'/settle','POST',{'status':'paid','reason':'核验金额','reference':'proration-expired','external_cents':o['amount_cents']},400);assert row(o)['status']=='cancelled';assert sql(f"SELECT count(*) FROM manual_settlements WHERE order_id={o['id']}")=='0'
 gid=seed();o=order();before=c.call('/wallet')[0]['balance_cents'];
 with concurrent.futures.ThreadPoolExecutor(max_workers=5) as pool:list(pool.map(lambda _:pay(o),range(5)))
 assert before-c.call('/wallet')[0]['balance_cents']==o['amount_cents'];assert sql(f"SELECT count(*) FROM grants WHERE user_id={uid} AND enabled")=='1';assert sql(f"SELECT count(*) FROM balance_ledger WHERE order_id={o['id']} AND kind='purchase'")=='1'
 # A concurrent traffic write must be observed after its row lock is released.
 gid=seed();o=order();e=state['env'];db=urllib.parse.urlsplit(e['DATABASE_URL']);pg={**os.environ,'PGPASSWORD':urllib.parse.unquote(db.password)};cmd=['psql','-h',db.hostname,'-p',str(db.port or 5432),'-U',urllib.parse.unquote(db.username),'-d',db.path[1:],'-At','-v','ON_ERROR_STOP=1'];proc=subprocess.Popen(cmd,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,env=pg);proc.stdin.write(f"BEGIN; UPDATE grants SET upload=1000000 WHERE id={gid}; SELECT 'LOCKED'; SELECT pg_sleep(0.5); COMMIT;\n");proc.stdin.close()
 while proc.stdout.readline().strip()!='LOCKED':
  assert proc.poll() is None
 pay(o,400);proc.wait(timeout=10);assert proc.returncode==0 and row(o)['status']=='cancelled';assert c.call('/subscription')[0]['grant']['id']==gid
 passed('changed grant basis invalidates orders, expired manual settlement blocked, concurrent pay debits once, and traffic updates cannot race past proration validation')
 # Scheduled monthly reset keeps the same paid basis; held orders remain payable.
 gid=seed();o=order();sql(f"UPDATE grants SET next_reset_at=now()-interval '1 second' WHERE id={gid}")
 deadline=time.monotonic()+40
 while sql(f"SELECT enabled FROM grants WHERE id={gid}")=='t' and time.monotonic()<deadline:time.sleep(.3)
 assert sql(f"SELECT enabled FROM grants WHERE id={gid}")=='f';assert row(o)['expected_grant']!=gid;pay(o);assert row(o)['status']=='paid' and c.call('/subscription')[0]['grant']['plan_id']==new
 # Already-created legacy orders migrate with an empty snapshot and still settle.
 gid=seed();o=order();sql(f"UPDATE orders SET proration_snapshot='{{}}' WHERE id={o['id']}");pay(o);assert row(o)['status']=='paid'
 gid=seed();o=order();ch=checkout(o);settlement={'status':'paid','reason':'已核对折抵订单实际到账','reference':'proration-valid-manual','external_cents':ch['external_cents']}
 a.call('/admin/orders/'+str(o['id'])+'/settle','POST',settlement);a.call('/admin/orders/'+str(o['id'])+'/settle','POST',settlement);assert row(o)['status']=='paid' and c.call('/subscription')[0]['grant']['credit_cents']==20000;assert sql(f"SELECT count(*) FROM manual_settlements WHERE order_id={o['id']}")=='1';assert c.call('/wallet')[0]['balance_cents']==0
 passed('scheduled monthly reset preserves pending proration, legacy order compatibility, and manual settlement uses matching external amount with idempotent fulfillment')
 gid=seed();fixture=root/'proration-browser.json';fixture.write_text(json.dumps({'origin':origin,'admin':scope['email'],'password':scope['secret'],'user':'proration@example.test','user_password':password,'plan':new,'old_plan':old,'cheap_plan':cheap,'uid':uid,'grant':gid,'output':str(root),'test_env':os.environ['ASTRIVA_TEST_ENV']}));fixture.chmod(0o600)
 subprocess.run(['node',str(pathlib.Path(__file__).with_name('proration-browser.mjs')),str(fixture)],check=True,env=os.environ)
 print('Proration artifacts:',root,flush=True)
finally:
 if state.get('process') and state['process'].poll() is None:state['process'].terminate();state['process'].wait(timeout=10)
