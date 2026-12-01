#!/usr/bin/env python3
"""Real PostgreSQL/HTTP regression: AFF settlement, administrative actions and URI subscriptions.
Uses the inherited *_test-only database guard. No real payment or production data.
"""
from enrollment import renew
import runpy,pathlib,uuid,json,urllib.request,urllib.error,urllib.parse,base64,concurrent.futures
n=runpy.run_path(str(pathlib.Path(__file__).with_name('operations.py')))
Client=n['Client'];sql=n['sql'];state=n['state'];start=n['start'];root=n['root'];passed=n['passed'];edit=n['edit'];savecfg=n['savecfg'];scope=n['scope'];net=n['n']['n']
def raw(url,status=200):
 try:r=urllib.request.urlopen(url,timeout=10)
 except urllib.error.HTTPError as e:r=e
 body=r.read();assert r.status==status,(r.status,body[:100]);return body,r.headers
def details(uid):return a.call('/admin/users/'+str(uid))[0]
def update(uid,**v):return a.call('/admin/users/'+str(uid),'PUT',edit(a,uid,**v))[0]
def user(label,inviter=None,balance=10000):
 email=label+'@example.test';pw='AFF-user-password-2026';uid=a.call('/admin/users','POST',{'email':email,'name':label,'password':pw})[0]['id'];update(uid,balance_cents=balance,inviter_email=details(inviter)['email'] if inviter else '')
 c=Client();c.login(email,pw);return c,uid

def order(c,cycle='monthly'):return c.call('/orders','POST',{'plan_id':pid,'cycle':cycle,'idempotency':str(uuid.uuid4())})[0]
def pay(c,o):return c.call('/orders/'+str(o['id'])+'/pay','POST',{})[0]
def confirm(uid,**kw):
 u=details(uid);return {'version':u['edit_version'],'grant_id':u['grant']['id'] if u['grant'] else None,**kw}
try:
 state['log']=(root/'aff-server.log').open('w');start();sql('DELETE FROM rate_limits; UPDATE site_settings SET registration_open=true;');a=Client();a.login(scope['email'],scope['secret']);admin_id=a.call('/me')[0]['user']['id']
 savecfg(a,commission_bps=1000,commission_first_only=True,email_verification=False,invite_required=False,email_whitelist=[],turnstile_login=False,turnstile_register=False,invite_code_limit=5)
 inviter,iid=user('aff-inviter',balance=0);buyer,uid=user('aff-buyer',iid);update(iid,commission_bps=2500)
 assert inviter.call('/invitations')[0]['commission_bps']==2500
 pid=a.call('/admin/plans','POST',dict(name='AFF 测试套餐',description='',price_cents=0,duration_days=30,traffic_bytes=1073741824,enabled=True,listed=True,prices={'monthly':1001,'reset':100},device_limit=0))[0]['id']
 cancelled=order(buyer);buyer.call('/orders/'+str(cancelled['id'])+'/cancel','POST',{})
 first=order(buyer);assert first['commission_cents']==250 and first['commission_first_only']
 with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:list(pool.map(lambda _:pay(buyer,first),range(2)))
 assert inviter.call('/wallet')[0]['balance_cents']==250
 reset=order(buyer,'reset');assert reset['commission_cents']==0;pay(buyer,reset)
 renewal=order(buyer);assert renewal['commission_cents']==0;pay(buyer,renewal)
 assert inviter.call('/wallet')[0]['balance_cents']==250
 savecfg(a,commission_first_only=False);renewal=order(buyer);assert renewal['commission_cents']==250;pay(buyer,renewal)
 update(iid,commission_bps=0);zero=order(buyer);assert zero['commission_cents']==0;pay(buyer,zero)
 update(iid,commission_bps=None);assert inviter.call('/invitations')[0]['commission_bps']==1000
 inherited=order(buyer);assert inherited['commission_cents']==100;pay(buyer,inherited)
 for v in [-1,10001]:a.call('/admin/users/'+str(iid),'PUT',edit(a,iid,commission_bps=v),400)
 assert sql(f"SELECT count(*) FROM balance_ledger WHERE order_id={first['id']} AND kind='commission'")=='1'
 passed('first paid purchase only, cancelled/reset exclusion, concurrent single credit, individual zero/override/system fallback and cent rounding')
 # Administrative assignment uses the same pricing/fulfilment and immutable order snapshots.
 second,sid=user('aff-second',iid);savecfg(a,commission_first_only=True)
 request=dict(plan_id=pid,cycle='monthly',idempotency=str(uuid.uuid4()))
 preview=a.call(f'/admin/users/{sid}/orders/quote','POST',request)[0]
 a.call(f'/admin/users/{sid}/orders','POST',request|{'expected_amount_cents':1},400)
 a.call(f'/admin/users/{sid}/orders','POST',request|{'user_version':preview['user_version']-1},400)
 assigned=a.call(f'/admin/users/{sid}/orders','POST',request|{'expected_amount_cents':preview['amount_cents'],'user_version':preview['user_version']})[0]
 again=a.call(f'/admin/users/{sid}/orders','POST',request)[0];assert assigned['id']==again['id'] and assigned['assigned_by']==admin_id and assigned['status']=='pending'
 savecfg(a,commission_bps=5000,commission_first_only=False);update(iid,commission_bps=9000)
 settle={'status':'paid','reason':'测试线下已收款','reference':'AFF-RECEIPT-1','external_cents':1001}
 with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:list(pool.map(lambda _:a.call(f"/admin/orders/{assigned['id']}/settle",'POST',settle),range(2)))
 assert sql(f"SELECT commission_cents FROM orders WHERE id={assigned['id']}")=='100'
 assert sql(f"SELECT count(*) FROM manual_settlements WHERE order_id={assigned['id']}")=='1'
 assert second.call('/subscription')[0]['grant']['plan_id']==pid
 assert all(x['user_id']==sid for x in a.call(f'/admin/orders?user_id={sid}')[0]['items'])
 assert all(x['user_id']==uid for x in buyer.call(f'/orders?user_id={sid}')[0]['items'])
 invites=a.call(f'/admin/users/{iid}/invitations')[0];assert {uid,sid}.issubset({x['id'] for x in invites['items']})
 passed('admin assignment quotes, stale amount/version rejection, idempotency, audited manual fulfilment and exact user-scoped history')
 # API authorization for every new entry point.
 for path in [f'/admin/users/{uid}/subscription',f'/admin/users/{uid}/invitations',f'/admin/users/{uid}/traffic']:
  Client().call(path,status=401);buyer.call(path,status=403)
 for path in [f'/admin/users/{uid}/rotate',f'/admin/users/{uid}/reset-traffic',f'/admin/users/{uid}/orders',f'/admin/users/{uid}/orders/quote']:buyer.call(path,'POST',{},422)
 buyer.call(f'/admin/users/{uid}/orders','POST',request,403);buyer.call(f'/admin/users/{uid}/orders/quote','POST',request,403)
 # Valid mutation bodies ensure admin authorization is reached, not just schema rejection.
 buyer.call(f'/admin/users/{uid}/rotate','POST',confirm(uid),403);buyer.call(f'/admin/users/{uid}/reset-traffic','POST',confirm(uid),403);buyer.call(f'/admin/users/{uid}','DELETE',confirm(uid,email=details(uid)['email']),403)
 csrf=a.csrf;a.csrf='';a.call(f'/admin/users/{uid}/rotate','POST',confirm(uid),403);a.csrf=csrf
 # Standard Base64 URI list: private authorization, IPv6, Chinese names, TLS choices and common password.
 nodes=[]
 for idx,server in enumerate(net['servers'][:2]):
  node=net['node'](server,pid,'通用 # 名称%20 / '+str(idx),21800+idx);node['address']='2001:db8::1' if idx else 'node.example.test';node['insecure']=bool(idx);nodes.append(a.call('/admin/nodes','POST',node)[0]['id'])
 account=buyer.call('/subscription')[0];oldurl=account['url'];wire=json.loads(raw(oldurl+'?format=sing-box')[0]);password=wire['outbounds'][1]['password']
 encoded,headers=raw(oldurl+'?format=base64');uris=base64.b64decode(encoded,validate=True).decode().splitlines();assert len(uris)==2 and headers['Content-Type'].startswith('text/plain') and 'upload=' in headers['subscription-userinfo'] and headers['cache-control']=='no-store'
 for idx,line in enumerate(uris):
  u=urllib.parse.urlsplit(line);q=urllib.parse.parse_qs(u.query,keep_blank_values=True);assert u.scheme=='anytls' and urllib.parse.unquote(u.username)==password and q['insecure']==[str(idx)] and urllib.parse.unquote(u.fragment)==f'通用 # 名称%20 / {idx} · {nodes[idx]}'
 assert urllib.parse.urlsplit(uris[1]).hostname=='2001:db8::1';assert raw(oldurl+'?format=general')[0]==encoded
 assert a.call(f'/admin/users/{uid}/subscription')[0]['url']==oldurl+'?format=base64'
 rotated=a.call(f'/admin/users/{uid}/rotate','POST',confirm(uid))[0];raw(oldurl+'?format=base64',404);newurl=rotated['url'].split('?')[0];newwire=json.loads(raw(newurl+'?format=sing-box')[0]);assert newwire['outbounds'][1]['password']!=password and len({x['password'] for x in newwire['outbounds'] if x['type']=='anytls'})==1
 passed('admin credential rotation invalidates old URLs; Base64 AnyTLS URI parsing, IPv6, Unicode, TLS flags and shared user credential')
 # New quota generation rejects stale reset requests and isolates delayed reports.
 gid=buyer.call('/subscription')[0]['grant']['id'];sql(f'UPDATE grants SET upload=123456,download=654321 WHERE id={gid}')
 server=net['servers'][0];token=renew(a,server)['token'];headers={'Authorization':'Bearer '+token};config=a.call('/agent/config',headers=headers)[0]
 before=buyer.call('/subscription')[0]['grant'];history=buyer.call('/traffic')[0]
 stale=confirm(uid);update(uid,name='更新后的用户');a.call(f'/admin/users/{uid}/reset-traffic','POST',stale,400)
 result=a.call(f'/admin/users/{uid}/reset-traffic','POST',confirm(uid))[0];after=buyer.call('/subscription')[0]['grant'];assert after['id']==result['grant_id']!=before['id'] and after['upload']==after['download']==0
 assert all(after[k]==before[k] for k in ['expires_at','reset_anchor','next_reset_at','quota_bytes']) and buyer.call('/traffic')[0]==history
 a.call(f'/admin/users/{uid}/reset-traffic','POST',confirm(uid,grant_id=gid),400)
 a.call('/agent/heartbeat','POST',dict(version='test',core_version='test',revision=config['revision'],running=True,error='',usage=[dict(run_id=str(uuid.uuid4()),grant_id=gid,node_id=nodes[0],multiplier_bps=10000,upload=999999,download=999999)]),headers=headers)
 assert buyer.call('/subscription')[0]['grant']['upload']==buyer.call('/subscription')[0]['grant']['download']==0
 assert a.call(f'/admin/users/{uid}/traffic')[0]==buyer.call('/traffic')[0]
 passed('traffic reset keeps expiry/anniversary/history and isolates late old-grant reports; stale confirmation rejected')
 # Pending withdrawals also prevent removal after the balance has been reserved.
 savecfg(a,withdrawal_enabled=True,withdrawal_methods=['alipay'])
 withdrawal=second.call('/wallet/withdraw','POST',{'method':'alipay','destination':'13800138000','chain':'','expected_cents':10000,'idempotency':str(uuid.uuid4())})[0]
 assert second.call('/wallet')[0]['balance_cents']==0
 a.call(f'/admin/users/{sid}','DELETE',confirm(sid,email=details(sid)['email']),400)
 a.call('/admin/withdrawals/'+str(withdrawal['id']),'POST',{'status':'rejected','reason':'测试退回提现余额'})
 assert second.call('/wallet')[0]['balance_cents']==10000
 passed('pending withdrawal blocks deletion even after reserving the entire balance')
 # Deletion preserves financial records, checks balances/pending orders and revokes authorization.
 a.call(f'/admin/users/{admin_id}','DELETE',confirm(admin_id,email=details(admin_id)['email']),400)
 a.call(f'/admin/users/{sid}','DELETE',confirm(sid,email=details(sid)['email']),400)
 update(sid,balance_cents=0);pending=order(second);a.call(f'/admin/users/{sid}','DELETE',confirm(sid,email=details(sid)['email']),400);second.call(f"/orders/{pending['id']}/cancel",'POST',{})
 second.call('/invitations','POST',{'count':1});secondurl=second.call('/subscription')[0]['url'];email=details(sid)['email'];counts=sql(f'SELECT count(*) FROM orders WHERE user_id={sid}')
 a.call(f'/admin/users/{sid}','DELETE',confirm(sid,email='wrong@example.test'),400)
 a.call(f'/admin/users/{sid}','DELETE',confirm(sid,email=email));second.call('/me',status=401);raw(secondurl+'?format=base64',404)
 assert a.call('/admin/users?q=aff-second')[0]['total']==0 and sql(f'SELECT count(*) FROM orders WHERE user_id={sid}')==counts
 a.call(f'/admin/users/{sid}/status','POST',{'enabled':True},404);a.call(f'/admin/users/{sid}',status=400)
 recreated=a.call('/admin/users','POST',{'email':email,'name':'重新注册','password':'New-account-password-2026'})[0];assert recreated['id']!=sid
 assert len(a.call(f'/admin/orders?user_id={sid}')[0]['items'])>=1
 passed('confirmed deletion blocks self/balances/pending orders, revokes sessions/subscriptions, hides tombstones and retains accounting with email reuse')
 print('AFF/user-action artifacts:',root,flush=True)
finally:
 if state.get('process') and state['process'].poll() is None:state['process'].terminate();state['process'].wait(timeout=10)
