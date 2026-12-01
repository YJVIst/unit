#!/usr/bin/env python3
"""Real PostgreSQL regression. Runs only on *_test databases, with signed fixture payments."""
import runpy,pathlib,json,uuid,hashlib,base64,struct,concurrent.futures,datetime,subprocess,os,urllib.request,urllib.error,time
w=runpy.run_path(str(pathlib.Path(__file__).with_name('wallet.py')))
n=w['n']
for key in ['sql','Client','state','start','passed','root','scope','savecfg','edit','origin']:globals()[key]=n[key]
def clear():sql('DELETE FROM rate_limits;')
def raw(c,path,body):
 req=urllib.request.Request(origin+'/api'+path,method='POST',data=json.dumps(body).encode(),headers={'Content-Type':'application/json','Origin':origin,'X-Requested-With':'Astriva','X-CSRF-Token':c.csrf})
 try:r=c.op.open(req,timeout=20)
 except urllib.error.HTTPError as e:r=e
 return r.status,json.loads(r.read())
def reg(email):
 c=Client();uid=c.call('/register','POST',{'email':email,'name':'新增功能测试','password':'Features-password-2026'},201)[0]['user']['id'];c.login(email,'Features-password-2026');return c,uid
# Exercise upgrade defaults without modifying the real security settings table.
upgrade_sql=pathlib.Path(__file__).resolve().parent.parent.joinpath('migrations/0017_turnstile_switch.sql').read_text()
sql("BEGIN; CREATE TEMP TABLE security_settings(config jsonb,version bigint); INSERT INTO security_settings VALUES ('{}',1),('{\"turnstile_login\":true}',1),('{\"turnstile_register\":true}',1),('{\"turnstile_enabled\":false,\"turnstile_login\":true}',1),('{\"turnstile_enabled\":true}',1);"+upgrade_sql+"DO $$ BEGIN IF (SELECT count(*) FROM security_settings WHERE (config->>'turnstile_enabled')::boolean)<>3 THEN RAISE EXCEPTION 'master migration lost protection'; END IF; END $$; ROLLBACK;")
try:
 state['log']=(root/'payments-captcha-server.log').open('w');start();clear();a=Client();a.login(scope['email'],scope['secret']);savecfg(a,email_whitelist=[],email_verification=False,invite_required=False,disallow_alias=False,turnstile_login=False,turnstile_register=False,image_captcha_enabled=False,smtp_host='')
 cfg=a.call('/operation-settings')[0];a.call('/operation-settings','PUT',{'version':cfg['version'],'config':cfg['config']|{'proration':False}})
 user,uid=reg('fees@example.test');other,otherid=reg('fees-other@example.test')
 def credit(cents):a.call('/admin/users/'+str(uid),'PUT',edit(a,uid,balance_cents=cents))
 def make_plan(name,monthly=10000):return a.call('/admin/plans','POST',dict(name=name,description='',price_cents=monthly,duration_days=30,traffic_bytes=1073741824,enabled=True,listed=True,prices={'monthly':monthly,'quarterly':monthly*3,'reset':1000}))[0]['id']
 pid=make_plan('手续费与续费测试')
 method={'name':'手续费支付宝','type':'alipay','gateway':'https://merchant.example.test/submit.php','pid':'1234','secret':'fee-fixture-key','enabled':True,'version':0,'fee_bps':350}
 user.call('/admin/payment-methods/0','PUT',method,403)
 for value in [-1,10001]:a.call('/admin/payment-methods/0','PUT',method|{'fee_bps':value},400)
 a.call('/admin/payment-methods/0','PUT',method|{'fee_bps':1.5},422);a.call('/admin/payment-methods/0','PUT',method)
 mid=next(m['id'] for m in a.call('/payment-methods')[0]['items'] if m['name']==method['name'])
 assert next(m for m in user.call('/payment-methods')[0]['items'] if m['id']==mid)['fee_bps']==350
 def change_fee(bps):
  m=next(m for m in a.call('/payment-methods')[0]['items'] if m['id']==mid)
  a.call('/admin/payment-methods/'+str(mid),'PUT',{k:m[k] for k in ['name','type','gateway','pid','enabled','version']}|{'secret':'','fee_bps':bps})
 def order(c=user,plan=None,coupon='',cycle='monthly'):
  clear();return c.call('/orders','POST',{'plan_id':plan or pid,'cycle':cycle,'coupon':coupon,'idempotency':str(uuid.uuid4())})[0]
 def checkout(o,external,**changes):return user.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':mid,'use_balance':True,'expected_external_cents':external}|changes)[0]
 def pay(o):return user.call('/orders/'+str(o['id'])+'/pay','POST',{})[0]
 def cancel(o,c=user):c.call('/orders/'+str(o['id'])+'/cancel','POST',{})
 def quote(coupon='',c=user,plan=None,cycle='monthly',status=200):return c.call('/orders/quote','POST',{'plan_id':plan or pid,'cycle':cycle,'coupon':coupon},status)[0]
 def notify(ch,**changes):return n['notify'](n['notification'](ch['url'],key='fee-fixture-key',**changes))
 credit(2500);o=order();user.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':mid,'use_balance':True},400)
 user.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':mid,'use_balance':True,'expected_external_cents':7500},400);assert user.call('/wallet')[0]['balance_cents']==2500
 ch=checkout(o,7850);assert (ch['held_cents'],ch['external_cents'],ch['fee_cents'])==(2500,7850,350)
 change_fee(600);assert checkout(o,7850)==ch
 wrong=n['notification'](ch['url'],key='fee-fixture-key',money='75.00');n['notify'](wrong,status=400)
 notify(ch);notify(ch);g=user.call('/subscription')[0]['grant'];assert g['credit_cents']==10000 and user.call('/wallet')[0]['balance_cents']==0
 saved=next(v for v in user.call('/orders')[0]['items'] if v['id']==o['id']);assert saved['fee_bps']==350 and saved['fee_cents']==350 and saved['amount_cents']==10000
 passed('percentage validation, integer fee, balance combination, expected-price confirmation, immutable fee snapshot and exact callback amount/idempotency')
 credit(1000);o=order();ch=checkout(o,9600);settle={'status':'paid','reason':'核验测试账单','reference':'fixture-fee-manual','external_cents':9600}
 a.call('/admin/orders/'+str(o['id'])+'/settle','POST',settle|{'external_cents':9000},400);a.call('/admin/orders/'+str(o['id'])+'/settle','POST',settle);expiry=user.call('/subscription')[0]['grant']['expires_at'];notify(ch);assert user.call('/subscription')[0]['grant']['expires_at']==expiry
 credit(1250);o=order();ch=checkout(o,9350);cancel(o);assert user.call('/wallet')[0]['balance_cents']==1250;notify(ch);notify(ch);assert user.call('/wallet')[0]['balance_cents']==10600;assert user.call('/subscription')[0]['grant']['expires_at']==expiry
 o=order();assert checkout(o,0)['paid'];assert next(v for v in user.call('/orders')[0]['items'] if v['id']==o['id'])['fee_cents']==0
 top=user.call('/wallet/topup','POST',{'amount_cents':500,'idempotency':str(uuid.uuid4())})[0];ch=checkout(top,500);assert ch['fee_cents']==0;notify(ch)
 small=make_plan('分位四舍五入',101);change_fee(250);o=order(plan=small);ch=checkout(o,104,use_balance=False);assert ch['fee_cents']==3;cancel(o);change_fee(600)
 passed('manual settlement includes fees; cancellation/late callback preserves money; wallet-only and topup exempt; fractional cents round correctly')
 def coupon(code,kind,bps=2000,uses=100,per=1,plans=None,enabled=True,expired=False):
  now=datetime.datetime.now(datetime.timezone.utc)
  a.call('/admin/coupons/0','PUT',{'code':code,'name':code,'kind':kind,'discount_bps':bps,'plan_ids':plans or [],'max_uses':uses,'per_user':per,'starts_at':(now-datetime.timedelta(days=2)).isoformat(),'expires_at':(now+datetime.timedelta(days=-1 if expired else 30)).isoformat(),'enabled':enabled})
  return next(c['id'] for c in a.call('/admin/coupons')[0]['items'] if c['code']==code)
 credit(200000);old=coupon('LONG-OLD','recurring',1000);o=order(coupon='LONG-OLD');assert o['kind']=='renew' and o['coupon_uses_slot'];pay(o);g=user.call('/subscription')[0]['grant'];assert g['coupon_id']==old
 sql(f"UPDATE grants SET upload=1234 WHERE id={g['id']}");anchor=g['reset_anchor'];nextreset=g['next_reset_at'];assert quote()['amount_cents']==9000
 single=coupon('RENEW-ONE','renewal',2000,uses=1);quote('RENEW-ONE',status=400);quote('LONG-OLD',status=400);assert quote()['coupon_locked'];sql(f"UPDATE grants SET coupon_id=NULL WHERE id={g['id']}");quote('RENEW-ONE',c=other,status=400);quote('RENEW-ONE',cycle='reset',status=400)
 a.call('/admin/grants','POST',{'user_id':otherid,'plan_id':pid})
 o=order(coupon='RENEW-ONE');assert o['amount_cents']==8000 and o['coupon_uses_slot'];quote('RENEW-ONE',c=other,status=400);cancel(o)
 reserved=order(c=other,coupon='RENEW-ONE');cancel(reserved,other)
 o=order(coupon='RENEW-ONE');assert quote('RENEW-ONE',c=other,status=400);ch=checkout(o,8480,use_balance=False);assert ch['fee_cents']==480;notify(ch)
 g=user.call('/subscription')[0]['grant'];assert (g['coupon_id'],g['upload'],g['reset_anchor'],g['next_reset_at'])==(None,1234,anchor,nextreset)
 assert quote()['amount_cents']==10000;quote('RENEW-ONE',status=400)
 newer=coupon('LONG-NEW','renewal_recurring',3000,uses=1);quote('LONG-NEW',cycle='reset',status=400);quote('LONG-NEW',plan=small,status=400);o=order(coupon='LONG-NEW');assert o['amount_cents']==7000;pay(o);assert user.call('/subscription')[0]['grant']['coupon_id']==newer
 sql(f"UPDATE coupons SET expires_at=now()-interval '1 second' WHERE id={newer}");assert quote()['amount_cents']==7000;quote('LONG-OLD',status=400);quote('RENEW-ONE',status=400)
 o=order();assert not o['coupon_uses_slot'];pay(o);assert next(c for c in a.call('/admin/coupons')[0]['items'] if c['id']==newer)['used']==1
 o=order(cycle='reset');pay(o);assert user.call('/subscription')[0]['grant']['coupon_id']==newer
 coupon('RENEW-EXPIRED','renewal',expired=True);quote('RENEW-EXPIRED',status=400);coupon('RENEW-WRONG','renewal',plans=[small]);quote('RENEW-WRONG',status=400);coupon('RENEW-OFF','renewal',enabled=False);quote('RENEW-OFF',status=400);coupon('FIRST-ONLY','first_month');quote('FIRST-ONLY',status=400)
 passed('renewal-only vouchers count reservations and release on cancellation; no stacking; existing discounts block all submitted coupons; traffic/reset schedule preserved; long-term renewal vouchers bind only on payment')
 coupon('RACE-ONE','renewal',uses=1);sql(f"UPDATE grants SET coupon_id=NULL WHERE user_id={uid} AND enabled");clear()
 def race(c):return raw(c,'/orders',{'plan_id':pid,'cycle':'monthly','coupon':'RACE-ONE','idempotency':str(uuid.uuid4())})
 with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:results=list(pool.map(race,[user,other]))
 assert sorted(r[0] for r in results)==[200,400],results
 winner=next(r[1] for r in results if r[0]==200);cancel(winner,user if winner['user_id']==uid else other)
 passed('concurrent renewal coupon use cannot exceed shared usage limit')
 # Expiry removes access immediately and rotates old credentials permanently on cleanup.
 expired,eid=reg('expiry@example.test');a.call('/admin/grants','POST',{'user_id':eid,'plan_id':pid});eg=expired.call('/subscription')[0]['grant'];oldurl=expired.call('/subscription')[0]['url'];assert oldurl
 before=next(v for v in a.call('/admin/plans')[0]['items'] if v['id']==pid)['active_users'];assert before>=3
 a.call('/admin/users/'+str(eid),'PUT',edit(a,eid,balance_cents=1000));pending=order(c=expired);pendingpay=expired.call('/orders/'+str(pending['id'])+'/checkout','POST',{'method_id':mid,'use_balance':True,'expected_external_cents':9600})[0];sql(f"UPDATE grants SET expires_at=now()-interval '1 second' WHERE id={eg['id']}")
 assert expired.call('/subscription')[0]['grant'] is None and expired.call('/subscription')[0]['url'] is None
 assert a.call('/admin/users/'+str(eid))[0]['grant'] is None
 assert a.call('/admin/users?q=expiry@example.test')[0]['items'][0]['grant'] is None
 assert next(v for v in a.call('/admin/plans')[0]['items'] if v['id']==pid)['active_users']==before-1
 req=urllib.request.Request(oldurl)
 try:urllib.request.urlopen(req);raise AssertionError('Expired subscription served')
 except urllib.error.HTTPError as e:assert e.code in [403,404]
 deadline=time.monotonic()+40
 while sql(f"SELECT enabled FROM grants WHERE id={eg['id']}")=='t' and time.monotonic()<deadline:time.sleep(.3)
 assert sql(f"SELECT enabled FROM grants WHERE id={eg['id']}")=='f'
 assert sql(f"SELECT status FROM orders WHERE id={pending['id']}")=='cancelled';assert expired.call('/wallet')[0]['balance_cents']==1000;notify(pendingpay);notify(pendingpay);assert expired.call('/wallet')[0]['balance_cents']==10600;assert expired.call('/subscription')[0]['grant'] is None
 a.call('/admin/grants','POST',{'user_id':eid,'plan_id':pid});assert expired.call('/subscription')[0]['url']!=oldurl
 try:urllib.request.urlopen(req);raise AssertionError('Old subscription revived')
 except urllib.error.HTTPError as e:assert e.code==404
 a.call('/admin/users/'+str(eid),'PUT',edit(a,eid,enabled=False));assert next(v for v in a.call('/admin/plans')[0]['items'] if v['id']==pid)['active_users']==before-1
 # Restore inherited discount for browser lock check.
 sql(f"UPDATE grants SET coupon_id={newer} WHERE user_id={uid} AND enabled")
 passed('expired package disappears immediately, periodic revocation cancels pending orders and old subscription URL never revives; valid package counts exclude expired/disabled users')
 # Image challenges: fixtures seed only the isolated database, never expose a production answer.
 savecfg(a,image_captcha_enabled=True);clear();anon=Client()
 def challenge(action='login',previous=None):
  data,headers=anon.call('/captcha/image?action='+action+('&previous='+previous if previous else ''));assert headers['cache-control']=='no-store';png=base64.b64decode(data['image'].split(',')[1]);assert png[:8]==b'\x89PNG\r\n\x1a\n' and struct.unpack('>II',png[16:24])==(224,72);assert set(data)=={'id','image','expires_in'}
  key=state['env']['ASTRIVA_DATA_KEY'];hashed=hashlib.sha256((key+':image:'+data['id']+':123456').encode()).hexdigest();sql(f"UPDATE image_captchas SET answer_hash=decode('{hashed}','hex') WHERE id='{data['id']}'")
  return {'id':data['id'],'answer':'123456'}
 login={'email':'fees@example.test','password':'Features-password-2026'}
 anon.call('/login','POST',login,400);p=challenge();anon.call('/login','POST',login|{'image_captcha':p|{'answer':'000000'}},400);anon.call('/login','POST',login|{'image_captcha':p},400)
 p=challenge();anon.call('/login','POST',login|{'image_captcha':p});anon.call('/login','POST',login|{'image_captcha':p},400)
 p=challenge();sql(f"UPDATE image_captchas SET expires_at=now()-interval '1 second' WHERE id='{p['id']}'");anon.call('/login','POST',login|{'image_captcha':p},400)
 p=challenge('register');anon.call('/login','POST',login|{'image_captcha':p},400)
 p=challenge();sql(f"UPDATE image_captchas SET ip_hash=decode(repeat('00',32),'hex') WHERE id='{p['id']}'");anon.call('/login','POST',login|{'image_captcha':p},400)
 p=challenge();new=challenge(previous=p['id']);anon.call('/login','POST',login|{'image_captcha':p},400);anon.call('/login','POST',login|{'image_captcha':new})
 p=challenge();savecfg(a,image_captcha_enabled=True);anon.call('/login','POST',login|{'image_captcha':p},400)
 p=challenge();clear()
 with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:results=list(pool.map(lambda _:raw(Client(),'/login',login|{'image_captcha':p}),range(2)))
 assert sorted(r[0] for r in results)==[200,400],results
 passed('PNG captcha is private/no-store, hashed, one-use, expiry/IP/action/config bound; refresh and parallel replay protections')
 p=challenge('register');anon.call('/register','POST',{'email':'image-register@example.test','name':'图形注册','password':'Features-password-2026','image_captcha':p},201)
 savecfg(a,smtp_host='smtp.example.test',smtp_from='sender@example.test');p=challenge('password_reset');anon.call('/password-reset/request','POST',{'email':'nonexistent@example.test','image_captcha':p});anon.call('/password-reset/request','POST',{'email':'nonexistent@example.test','image_captcha':p},400)
 anon.call('/password-reset/confirm','POST',{'email':'fees@example.test','code':'123456','password':'New-password-2026','password_confirm':'New-password-2026'},400)
 savecfg(a,email_verification=True);anon.call('/register/email-code','POST',{'email':'send@example.test'},400);savecfg(a,email_verification=False)
 savecfg(a,turnstile_enabled=True,turnstile_login=True,turnstile_register=True,turnstile_site_key='fixture-site-key',turnstile_secret='fixture-secret');p=challenge();failure=anon.call('/login','POST',login|{'image_captcha':p},400)[0];assert '人机验证' in failure['error'];failure=anon.call('/login','POST',login|{'turnstile_token':'fixture-token'},400)[0];assert '图形验证码' in failure['error']
 # Master switch suppresses only Cloudflare; saved scope/key settings survive toggling.
 encrypted=sql("SELECT config->>'turnstile_secret' FROM security_settings")
 savecfg(a,turnstile_enabled=False);public=anon.call('/public')[0]['security'];assert not public['turnstile_login'] and not public['turnstile_register'] and not public['turnstile_recovery'] and public['image_captcha_enabled']
 kept=a.call('/admin/security-settings')[0];assert kept['config']['turnstile_login'] and kept['config']['turnstile_register'] and kept['has_turnstile_secret'];assert sql("SELECT config->>'turnstile_secret' FROM security_settings")==encrypted
 anon.call('/login','POST',login,400);p=challenge();anon.call('/login','POST',login|{'image_captcha':p})
 p=challenge('register');anon.call('/register','POST',{'email':'master-off@example.test','name':'开关注册','password':'Features-password-2026','image_captcha':p},201)
 p=challenge('password_reset');anon.call('/password-reset/request','POST',{'email':'missing@example.test','image_captcha':p})
 savecfg(a,image_captcha_enabled=False);anon.call('/login','POST',login)
 savecfg(a,turnstile_enabled=True);anon.call('/login','POST',login,400);assert anon.call('/public')[0]['security']['turnstile_recovery']
 savecfg(a,turnstile_enabled=False,image_captcha_enabled=True)
 passed('Turnstile master switch disables login/register/recovery provider gates, preserves scopes/sealed keys, leaves image validation enforced and restores protection on re-enable')
 savecfg(a,turnstile_login=False,turnstile_register=False);clear()
 # Exercise one fixed-window bucket rather than accidentally crossing a minute boundary.
 left=60-time.time()%60
 if left<20:time.sleep(left+.1)
 for _ in range(30):anon.call('/captcha/image?action=login')
 anon.call('/captcha/image?action=login',status=429)
 savecfg(a,image_captcha_enabled=False);clear();anon.call('/captcha/image?action=login',status=400);anon.call('/login','POST',login)
 passed('registration/email-code/recovery enforcement, independent Cloudflare+image requirements, issuance limits and disabled-mode compatibility')
 fixture=root/'fee-captcha-browser.json';fixture.write_text(json.dumps({'origin':origin,'admin':scope['email'],'password':scope['secret'],'user':'fees@example.test','user_password':'Features-password-2026','uid':uid,'plan':pid,'method':mid,'output':str(root),'test_env':os.environ['ASTRIVA_TEST_ENV']}));fixture.chmod(0o600)
 subprocess.run(['node',str(pathlib.Path(__file__).with_name('fee-captcha-browser.mjs')),str(fixture)],env=os.environ,check=True)
 print('Fee/captcha/coupon artifacts:',root,flush=True)
finally:
 if state.get('process') and state['process'].poll() is None:state['process'].terminate();state['process'].wait(timeout=10)
