#!/usr/bin/env python3
"""Targeted one-time billing, second-factor and subscription policy integration.
Requires an isolated PostgreSQL database ending in _test; never use deployment data.
"""
import pathlib,hashlib,hmac,base64,struct,uuid,concurrent.futures,datetime
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
def otp(secret):
 key=base64.b32decode(secret+'='*((8-len(secret)%8)%8));digest=hmac.new(key,struct.pack('>Q',int(time.time())//30),hashlib.sha1).digest();offset=digest[-1]&15
 return str((int.from_bytes(digest[offset:offset+4],'big')&0x7fffffff)%1000000).zfill(6)
def clear():sql('DELETE FROM rate_limits')
def raw(client,url,headers=None,body=None,method='GET'):
 try:r=client.op.open(urllib.request.Request(url,headers=headers or {},data=body,method=method),timeout=75)
 except urllib.error.HTTPError as e:r=e
 return r.status,r.read(),r.headers
try:
 start();a=Client();a.login(email,secret);pw='New-features-test-password-2026';address='mfa@example.test';u=Client()
 uid=u.call('/register','POST',dict(email=address,name='二步验证测试',password=pw),201)[0]['user']['id'];u.login(address,pw)
 old=Client();old.login(address,pw)
 for path,body in [('/two-factor/setup',{'password':pw}),('/two-factor/enable',{'code':'123456'}),('/two-factor/disable',{'password':pw,'code':'123456'}),('/two-factor/backups',{'password':pw,'code':'123456'})]:Client().call(path,'POST',body,401)
 u.call('/admin/subscription-access',status=403);u.call('/admin/subscription-access/preview','POST',{'ip':'8.8.8.8','ua':'test'},403)
 u.call('/admin/subscription-access/geoip/download','POST',{},403);u.call('/admin/users/1/two-factor/disable','POST',{'password':pw},403)
 u.call('/two-factor/setup','POST',{'password':pw},403,{'X-CSRF-Token':'invalid'});u.call('/two-factor/setup','POST',{'password':pw},403,{'Origin':'https://attacker.example.test'})
 passed('new security mutations reject anonymous users, non-administrators, missing CSRF and cross-origin requests')
 u.call('/two-factor/setup','POST',{'password':'incorrect-password'},400)
 setup=u.call('/two-factor/setup','POST',{'password':pw})[0];assert setup['qr'].startswith('data:image/png;base64,') and len(setup['secret'])>=32
 assert sql(f'SELECT pending_secret FROM user_second_factors WHERE user_id={uid}').startswith('v1:')
 old.call('/two-factor/enable','POST',{'code':otp(setup['secret'])},400)
 codes=u.call('/two-factor/enable','POST',{'code':otp(setup['secret'])})[0]['backup_codes'];assert len(codes)==10 and len(set(codes))==10
 old.call('/me',status=401);assert u.call('/two-factor')[0]=={'enabled':True,'backup_remaining':10}
 c=Client();challenge,headers=c.call('/login','POST',dict(email=address,password=pw));assert challenge['two_factor_required'] and 'set-cookie' not in headers and 'csrf' not in challenge
 c.call('/me',status=401);c.call('/login/two-factor','POST',dict(challenge=challenge['challenge'],code=otp(setup['secret'])),400)
 def proof(client,ch,code,status=200):return client.call('/login/two-factor','POST',{'challenge':ch['challenge'],'code':code},status)[0]
 proof(c,challenge,codes[0]);assert c.call('/me')[0]['user']['id']==uid;proof(Client(),challenge,codes[1],400)
 assert u.call('/two-factor')[0]['backup_remaining']==9
 clear();ch=Client().login(address,pw)
 for _ in range(5):proof(Client(),ch,'not-a-code',400)
 proof(Client(),ch,codes[1],400)
 passed('TOTP setup requires password and same session; enabling revokes other sessions; first factor yields no cookie; replay and five-guess challenges fail closed')
 clear();ch1=Client().login(address,pw);ch2=Client().login(address,pw)
 def race(ch):
  try:proof(Client(),ch,codes[1]);return True
  except AssertionError as e:assert e.args[0][1]==400;return False
 with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:assert sum(pool.map(race,[ch1,ch2]))==1
 clear();sql(f'UPDATE user_second_factors SET last_counter=-1 WHERE user_id={uid}')
 ch=Client().login(address,pw);proof(Client(),ch,otp(setup['secret']));ch=Client().login(address,pw);proof(Client(),ch,otp(setup['secret']),400)
 # Valid email first factor is independently consumed, but cannot create a session.
 code='482193';key=env['ASTRIVA_DATA_KEY'].lower();digest=hashlib.sha256((key+':email-login:'+address+':'+code).encode()).hexdigest()
 sql("UPDATE security_settings SET config=config||'{\"smtp_host\":\"smtp.example.test\",\"smtp_port\":1,\"smtp_from\":\"sender@example.test\"}'::jsonb")
 sql(f"INSERT INTO email_logins(user_id,email,password_hash,code_hash,encrypted_code,delivered) SELECT id,email,password_hash,decode('{digest}','hex'),'',true FROM users WHERE id={uid}")
 mail=Client();ch,headers=mail.call('/login/email/confirm','POST',{'email':address,'code':code});assert ch['two_factor_required'] and 'set-cookie' not in headers
 mail.call('/me',status=401);proof(mail,ch,codes[2]);assert mail.call('/me')[0]['user']['id']==uid
 clear();newcodes=u.call('/two-factor/backups','POST',{'password':pw,'code':codes[3]})[0]['backup_codes'];assert len(newcodes)==10
 ch=Client().login(address,pw);proof(Client(),ch,codes[4],400);proof(Client(),ch,newcodes[0])
 clear();ch=Client().login(address,pw);proof(Client(),ch,newcodes[1],200)
 ch=Client().login(address,pw);sql(f"UPDATE login_challenges SET expires_at=now()-interval '1 second' WHERE user_id={uid}");proof(Client(),ch,newcodes[2],400)
 ch=Client().login(address,pw)
 c2=Client();c2.call('/login/two-factor','POST',{'challenge':ch['challenge'],'code':newcodes[2]},400,{'User-Agent':'different-client'})
 pending=Client().login(address,pw)
 sql(f"UPDATE users SET password_hash=password_hash||'x' WHERE id={uid}");proof(Client(),pending,newcodes[2],400);sql(f"UPDATE users SET password_hash=left(password_hash,length(password_hash)-1) WHERE id={uid}")
 a.call(f'/admin/users/{uid}/two-factor/disable','POST',{'password':'bad'},400)
 a.call(f'/admin/users/{uid}/two-factor/disable','POST',{'password':secret})
 u.call('/me',status=401);proof(Client(),pending,newcodes[2],400);assert not Client().login(address,pw)['user']['two_factor_enabled']
 assert sql(f'SELECT count(*) FROM second_factor_backups WHERE user_id={uid}')=='0'
 public=raw(Client(),origin+'/api/public')[1];assert setup['secret'].encode() not in public
 passed('password and email login both require factor two; TOTP steps and concurrent recovery codes are single-use; regeneration, expiry, browser binding, password changes and administrator recovery are enforced')
 # A separate ordinary user exercises the complete billing lifecycle.
 clear();buyer=Client();buyer_id=buyer.call('/register','POST',dict(email='flow@example.test',name='一次性流量测试',password=pw),201)[0]['user']['id'];buyer.login('flow@example.test',pw)
 sql(f'UPDATE users SET balance_cents=1000000 WHERE id={buyer_id}')
 def plan(name,prices):return a.call('/admin/plans','POST',dict(name=name,description='一次性流量\n可付费重置',price_cents=0,traffic_bytes=1000000,device_limit=2,enabled=True,listed=True,prices=prices))[0]['id']
 pid=plan('混合周期测试',{'one_time':10000,'monthly':4000,'reset':2000});other=plan('更换测试',{'one_time':30000,'monthly':10000,'reset':1000})
 def buy(pid,cycle):
  clear();return buyer.call('/orders','POST',{'plan_id':pid,'cycle':cycle,'idempotency':str(uuid.uuid4())})[0]
 def pay(o):return buyer.call('/orders/'+str(o['id'])+'/pay','POST',{})[0]
 o=buy(pid,'one_time');assert o['kind']=='new' and o['months']==0;before=buyer.call('/wallet')[0]['balance_cents'];pay(o);pay(o)
 g=buyer.call('/subscription')[0]['grant'];gid=g['id'];assert g['one_time'] and g['expires_at'] is None and g['next_reset_at'] is None and g['quota_bytes']==1000000
 assert before-buyer.call('/wallet')[0]['balance_cents']==10000
 assert sql(f"SELECT count(*) FROM balance_ledger WHERE order_id={o['id']} AND kind='purchase'")=='1'
 buyer.call('/orders/quote','POST',{'plan_id':pid,'cycle':'one_time'},400)
 buyer.call('/auto-renewal','PUT',{'enabled':True,'cycle':'monthly','version':0},400)
 sql(f"UPDATE grants SET next_reset_at=now()-interval '2 days',upload=1000000 WHERE id={gid}")
 token='a'*64;sql(f"INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('{hashlib.sha256(token.encode()).hexdigest()}','hex'));INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) VALUES(1000,100,'fixture','node.example.test',20443,'node.example.test','acme','node.example.test');INSERT INTO node_plans VALUES(1000,{pid}),(1000,{other})")
 profile=buyer.call('/subscription')[0];url=profile['url'];assert not profile['nodes'];assert raw(Client(),url)[0]==403
 admit={'grant_id':gid,'node_id':1000,'ip':'203.0.113.1'};assert not Client().call('/agent/device-admit','POST',admit,headers={'Authorization':'Bearer '+token})[0]['allowed']
 # Restart triggers the ordinary periodic worker; a one-time grant must remain exhausted.
 process.terminate();process.wait(timeout=10);start();time.sleep(1)
 assert sql(f'SELECT upload FROM grants WHERE id={gid}')=='1000000' and buyer.call('/subscription')[0]['grant']['id']==gid
 reset=buy(pid,'reset');pay(reset);fresh=buyer.call('/subscription')[0]['grant'];assert fresh['one_time'] and fresh['id']!=gid and fresh['upload']==fresh['download']==0 and fresh['expires_at'] is None
 status,body,headers=raw(Client(),url);assert status==200 and 'expire=' not in headers['subscription-userinfo']
 assert not Client().call('/agent/device-admit','POST',admit,headers={'Authorization':'Bearer '+token})[0]['allowed'];admit['grant_id']=fresh['id'];assert Client().call('/agent/device-admit','POST',admit,headers={'Authorization':'Bearer '+token})[0]['allowed']
 passed('one-time purchase and duplicate settlement, null public expiry, no automatic renewal/monthly reset, quota exhaustion and paid reset, retired grant denial and no client expiry header')
 # One-time -> recurring even on the same plan is a change, not an extension to year 9999.
 setting=a.call('/operation-settings')[0];a.call('/operation-settings','PUT',{'config':setting['config']|{'proration':True},'version':setting['version']})
 sql(f"UPDATE grants SET upload=250000,credit_cents=10000 WHERE id={fresh['id']}")
 q=buyer.call('/orders/quote','POST',{'plan_id':other,'cycle':'monthly'})[0];assert q['credit_cents']==7500 and q['kind']=='change'
 changed=buy(pid,'monthly');assert changed['kind']=='change';pay(changed);periodic=buyer.call('/subscription')[0]['grant'];assert not periodic['one_time'] and periodic['expires_at'] and periodic['upload']==0
 changed=buy(pid,'one_time');assert changed['kind']=='change';pay(changed);assert buyer.call('/subscription')[0]['grant']['one_time']
 a.call('/admin/users/'+str(buyer_id)+'/reset-traffic','POST',{'version':int(sql(f'SELECT edit_version FROM users WHERE id={buyer_id}')),'grant_id':buyer.call('/subscription')[0]['grant']['id']})
 assert buyer.call('/subscription')[0]['grant']['one_time']
 passed('remaining-traffic proration and same-plan switching between recurring and one-time preserve billing semantics')
 # One-time orders still obey coupon eligibility and signed payment settlement.
 clear();cash=Client();cash.login(address,pw);now=datetime.datetime.now(datetime.timezone.utc)
 for kind in ['first_month','renewal','renewal_recurring','recurring']:
  coupon={'code':'ONCE'+kind.upper().replace('_','-'),'name':'一次性优惠测试','kind':kind,'discount_bps':1000,'plan_ids':[pid],'max_uses':100,'per_user':10,'starts_at':(now-datetime.timedelta(days=1)).isoformat(),'expires_at':(now+datetime.timedelta(days=30)).isoformat(),'enabled':True}
  a.call('/admin/coupons/0','PUT',coupon)
  result=cash.call('/orders/quote','POST',{'plan_id':pid,'cycle':'one_time','coupon':coupon['code']},200 if kind=='recurring' else 400)[0]
  if kind=='recurring':assert result['discount_cents']==1000
 for allowed_cycle,rejected_cycle in [('one_time','monthly'),('monthly','one_time')]:
  code='SCOPE-'+allowed_cycle.replace('_','-').upper()
  a.call('/admin/coupons/0','PUT',coupon|{'code':code,'cycles':[allowed_cycle]})
  cash.call('/orders/quote','POST',{'plan_id':pid,'cycle':allowed_cycle,'coupon':code})
  for plan_id,cycle in [(other,allowed_cycle),(pid,rejected_cycle)]:
   cash.call('/orders/quote','POST',{'plan_id':plan_id,'cycle':cycle,'coupon':code},400)
   cash.call('/orders','POST',{'plan_id':plan_id,'cycle':cycle,'coupon':code,'idempotency':str(uuid.uuid4())},400)
 for kind in ['first_month','renewal','renewal_recurring']:
  a.call('/admin/coupons/0','PUT',coupon|{'code':'INVALID-ONCE','kind':kind,'cycles':['one_time']},400)
 method={'name':'一次性支付测试','type':'alipay','gateway':'https://merchant.example.test/submit.php','pid':'12345','secret':'one-time-test-merchant-key','enabled':True,'fee_bps':300,'version':0};a.call('/admin/payment-methods/0','PUT',method)
 mid=next(m['id'] for m in a.call('/payment-methods')[0]['items'] if m['name']==method['name'])
 o=cash.call('/orders','POST',{'plan_id':pid,'cycle':'one_time','coupon':'ONCERECURRING','idempotency':str(uuid.uuid4())})[0]
 checkout=cash.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':mid,'use_balance':False,'expected_external_cents':9270})[0]
 fields=dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(checkout['url']).query));v={k:fields[k] for k in ['pid','type','out_trade_no','name','money']};v.update(trade_no='ONCE'+fields['out_trade_no'],trade_status='TRADE_SUCCESS',sign_type='MD5');v['sign']=hashlib.md5(('&'.join(k+'='+str(v[k]) for k in sorted(v) if k not in ['sign','sign_type'] and str(v[k])!='')+method['secret']).encode()).hexdigest()
 assert raw(Client(),origin+'/payment/notify?'+urllib.parse.urlencode(v|{'sign':'0'*32}))[0]==400
 for _ in range(2):assert raw(Client(),origin+'/payment/notify?'+urllib.parse.urlencode(v))[:2]==(200,b'success')
 cg=cash.call('/subscription')[0]['grant'];assert cg['one_time'] and cg['coupon_id'] is None and cg['credit_cents']==9000 and cg['expires_at'] is None
 assert sql(f"SELECT count(*) FROM grants WHERE user_id={uid} AND enabled")=='1'
 passed('one-time coupons reject first-month/renewal-only use; signed gateway settlement includes fees, rejects forgery and duplicate fulfillment; recurring coupon is not carried into a perpetual grant')
 # Administrator mode changes must also respect the selected monthly reset policy.
 def editmode(one_time):
  detail=a.call('/admin/users/'+str(uid))[0];user=detail['user'] if 'user' in detail else detail
  fields={k:user[k] for k in ['email','name','balance_cents','enabled','role','device_limit','commission_bps']}
  fields.update(password='',inviter_email='',version=user['edit_version'],plan_id=pid,quota_bytes=1000000,used_bytes=None,one_time=one_time,expires_at=None if one_time else (now+datetime.timedelta(days=30)).isoformat())
  a.call('/admin/users/'+str(uid),'PUT',fields)
 editmode(False);periodic=cash.call('/subscription')[0]['grant'];assert not periodic['one_time'] and periodic['next_reset_at']
 pref=cash.call('/auto-renewal')[0];cash.call('/auto-renewal','PUT',{'enabled':True,'cycle':'monthly','version':pref['version']})
 editmode(True);assert not cash.call('/auto-renewal')[0]['enabled']
 assert cash.call('/subscription')[0]['grant']['next_reset_at'] is None
 passed('administrator changes between no-expiry and recurring grants restore reset schedule and disable inapplicable automatic renewal')
 once_only=plan('仅一次性免费',{'one_time':0,'monthly':None,'reset':100})
 def assign(plan_id,**mode):
  a.call('/admin/grants','POST',dict(user_id=uid,plan_id=plan_id,**mode))
  return cash.call('/subscription')[0]['grant']
 assert assign(once_only)['expires_at'] is None
 a.call('/admin/grants','POST',dict(user_id=uid,plan_id=once_only,one_time=False),400)
 assert assign(pid,one_time=True)['next_reset_at'] is None
 periodic=assign(pid)
 days=(datetime.datetime.fromisoformat(periodic['expires_at'])-datetime.datetime.now(datetime.timezone.utc)).total_seconds()/86400
 assert not periodic['one_time'] and abs(days-30)<0.001
 clear()
 def gate(**updates):
  v=a.call('/admin/subscription-access')[0];a.call('/admin/subscription-access','PUT',{'config':v['config']|updates,'version':v['version']});return v
 gate(ua_allow=['sing-box'],ua_deny=['evil'],ip_allow=[],ip_deny=[])
 assert raw(Client(),url,{'User-Agent':'Sing-Box/1.14'})[0]==200
 assert raw(Client(),url,{'User-Agent':'curl/1'})[0]==404
 assert raw(Client(),url,{'User-Agent':'sing-box evil'})[0]==404
 gate(ua_allow=[],ua_deny=[],ip_allow=['127.0.0.0/8'],ip_deny=[]);assert raw(Client(),url)[0]==200
 gate(ip_deny=['127.0.0.1']);assert raw(Client(),url,{'X-Real-IP':'8.8.8.8','X-Forwarded-For':'8.8.8.8','CF-IPCountry':'US'})[0]==404
 assert a.call('/me')[0]['user']['role']=='admin' and buyer.call('/me')[0]['user']['id']==buyer_id
 gate(ip_allow=['::ffff:127.0.0.1/128'],ip_deny=[]);assert raw(Client(),url)[0]==200
 v=a.call('/admin/subscription-access')[0];a.call('/admin/subscription-access','PUT',{'config':v['config']|{'ip_deny':["'); DROP TABLE users; --"]},'version':v['version']},400)
 a.call('/admin/subscription-access','PUT',{'config':v['config']|{'country_allow':['US']},'version':v['version']},400)
 gate(ip_allow=[],probe_protection=True,per_ip_minute=300,failed_per_ip_minute=3)
 for _ in range(3):assert raw(Client(),origin+'/subscribe/'+'f'*64)[0]==404
 assert raw(Client(),url)[0]==404
 gate(probe_protection=False);assert raw(Client(),url)[0]==200
 assert sql('SELECT count(*) FROM users')=='3'
 passed('subscription-only UA/IP/CIDR rules, deny precedence, IPv4-mapped IPv6, untrusted forwarding/geography headers, invalid input and failed-token probe limits')
 # Install a real local database when supplied; no public IP query service is used.
 if env.get('ASTRIVA_TEST_GEOIP'):
  file=pathlib.Path(env['ASTRIVA_TEST_GEOIP']);data=file.read_bytes();header={'Content-Type':'application/octet-stream','Origin':origin,'X-Requested-With':'Astriva','X-CSRF-Token':a.csrf}
  assert raw(Client(),origin+'/api/admin/subscription-access/geoip/upload',header,b'invalid database','POST')[0]==401
  assert raw(a,origin+'/api/admin/subscription-access/geoip/upload',header,data,'POST')[0]==200
  country=a.call('/admin/subscription-access/preview','POST',{'ip':'8.8.8.8','ua':'sing-box'})[0]['country'];assert country
  gate(country_allow=[country]);assert a.call('/admin/subscription-access/preview','POST',{'ip':'8.8.8.8','ua':'sing-box'})[0]['allowed'];assert raw(Client(),url,{'CF-IPCountry':country})[0]==404
  gate(country_deny=[country]);assert not a.call('/admin/subscription-access/preview','POST',{'ip':'8.8.8.8','ua':'sing-box'})[0]['allowed'];gate(country_allow=[],country_deny=[])
  passed('real local MMDB lookup, region allow/deny overlap, unknown/private geography and forged country headers cannot bypass allowlist')
  if env.get('ASTRIVA_TEST_GEOIP_DOWNLOAD')=='1':
   clear();status,body,_=raw(a,origin+'/api/admin/subscription-access/geoip/download',{'Origin':origin,'X-Requested-With':'Astriva','X-CSRF-Token':a.csrf},b'','POST');assert status==200,(status,body)
   assert a.call('/admin/subscription-access')[0]['geo_source']=='DB-IP Lite · CC BY 4.0'
   passed('real HTTPS DB-IP download, bounded gzip extraction and local country database installation')
 artifact={'origin':origin,'admin_email':email,'admin_password':secret,'user_email':address,'user_password':pw,'buyer_email':'flow@example.test','buyer_password':pw,'output':str(root),'plan_id':pid,'test_env':env.get('ASTRIVA_TEST_ENV')}
 (root/'browser.json').write_text(json.dumps(artifact));(root/'browser.json').chmod(0o600)
 if os.environ.get('ASTRIVA_TEST_BROWSER')=='1':subprocess.run(['node',str(pathlib.Path(__file__).with_name('plans-security-browser.mjs')),str(root/'browser.json')],check=True,env=os.environ)
 print('Artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
