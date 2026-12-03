#!/usr/bin/env python3
"""Stage4: real Postgres/HTTP tests. Merchant notifications are signed fixtures, not real payments."""
from enrollment import renew as renew_enrollment
import runpy,pathlib,json,uuid,hashlib,urllib.parse,urllib.request,urllib.error,concurrent.futures,datetime,time
n=runpy.run_path(str(pathlib.Path(__file__).with_name('commerce.py')))
sql=n['sql'];Client=n['Client'];scope=n['scope'];state=n['state'];start=n['start'];passed=n['passed'];origin=n['origin'];edit=n['edit'];savecfg=n['savecfg'];root=n['root']
def clear():sql('DELETE FROM rate_limits;')
def reg(email):
 c=Client();uid=c.call('/register','POST',{'email':email,'name':'运营测试','password':'Operations-password-2026'},201)[0]['user']['id'];c.login(email,'Operations-password-2026');return c,uid
def credit(c,uid,cents):a.call('/admin/users/'+str(uid),'PUT',edit(a,uid,balance_cents=cents))
def order(c,p,cycle='monthly',coupon=''):return c.call('/orders','POST',dict(plan_id=p,cycle=cycle,coupon=coupon,idempotency=str(uuid.uuid4())))[0]
def pay(c,o):return c.call('/orders/'+str(o['id'])+'/pay','POST',{})[0]
def cancel(c,o):return c.call('/orders/'+str(o['id'])+'/cancel','POST',{})[0]
def plan_payload(p):return {k:p[k] for k in ['name','description','price_cents','duration_days','traffic_bytes','enabled','device_limit','prices','listed','version']}
def sign(v,key):return hashlib.md5(('&'.join(k+'='+str(v[k]) for k in sorted(v) if k not in ['sign','sign_type'] and str(v[k])!='')+key).encode()).hexdigest()
def notification(url,key='test-merchant-key',**changes):
 f=dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(url).query));v={k:f[k] for k in ['pid','type','out_trade_no','name','money']};v.update(trade_no='T'+f['out_trade_no'],trade_status='TRADE_SUCCESS',sign_type='MD5');v.update(changes);v['sign']=sign(v,key);return v

def notify(v,status=200,duplicate=False):
 req=origin+'/payment/notify?'+urllib.parse.urlencode(v)+('&pid='+v['pid'] if duplicate else '')
 try:r=urllib.request.urlopen(req)
 except urllib.error.HTTPError as e:r=e
 body=r.read();assert r.status==status,(r.status,body[:100]);assert body==b'success' if status==200 else True
 return body
try:
 state['log']=(root/'operations-server.log').open('w');start();clear();a=Client();a.login(scope['email'],scope['secret']);savecfg(a,email_verification=False,invite_required=False,email_whitelist=[],smtp_host='',turnstile_login=False)
 # Upgrade an existing saved sketch selection without changing icon/subscription choices.
 appearance=a.call('/operation-settings')[0]
 sql("UPDATE operation_settings SET config=jsonb_set(config,'{theme}','\"sketch\"'::jsonb); DELETE FROM _sqlx_migrations WHERE version=7;")
 state['process'].terminate();state['process'].wait(timeout=10);start()
 upgraded=a.call('/operation-settings')[0]
 assert upgraded['config']==appearance['config'] and upgraded['version']==appearance['version']+1
 a.call('/operation-settings','PUT',{'version':upgraded['version'],'config':upgraded['config']|{'theme':'sketch'}},400)
 assert a.call('/operation-settings')[0]==upgraded
 passed('retired theme migration preserves icon/subscription settings and rejects obsolete skin selection')
 a.call('/admin/users/'+str(n['bid']),'PUT',edit(a,n['bid'],enabled=True));buyer=Client();buyer.login('buyer@example.test','Changed-buyer-password-2026');bid=buyer.call('/me')[0]['user']['id'];credit(buyer,bid,200000)
 pid=n['pid'];g=buyer.call('/subscription')[0]['grant'];sql(f"UPDATE grants SET upload=12345,download=67890 WHERE id={g['id']}");renew=order(buyer,pid);pay(buyer,renew);g2=buyer.call('/subscription')[0]['grant'];assert g2['id']==g['id'] and g2['upload']==12345 and g2['download']==67890 and g2['reset_anchor']==g['reset_anchor'] and g2['expires_at']>g['expires_at']
 p=next(p for p in a.call('/admin/plans')[0]['items'] if p['id']==pid);p['listed']=False;a.call('/admin/plans/'+str(pid),'PUT',plan_payload(p));stranger,suid=reg('shopper@example.test');stranger.call('/orders/quote','POST',{'plan_id':pid,'cycle':'monthly'},400);renew=order(buyer,pid);pay(buyer,renew);assert all(p['id']!=pid for p in stranger.call('/subscription')[0]['plans']);reset=order(buyer,pid,'reset');pay(buyer,reset);g3=buyer.call('/subscription')[0]['grant'];assert g3['upload']==0 and g3['reset_anchor']==g['reset_anchor']
 passed('renewal preserves usage and purchase anchor; unlisted plans reject new purchase but allow legacy renewal/reset')
 p=next(p for p in a.call('/admin/plans')[0]['items'] if p['id']==pid);payload=plan_payload(p)|{'traffic_bytes':2*1073741824,'listed':True,'apply_existing':True};a.call('/admin/plans/'+str(pid),'PUT',payload);a.call('/admin/plans/'+str(pid),'PUT',payload,400);assert buyer.call('/subscription')[0]['grant']['quota_bytes']==2*1073741824
 passed('optimistic plan edits and explicit propagation update current quotas without resetting usage')
 # Two independent payment methods; backend signs amount, method and callback, not browser return.
 for typ,name in [('alipay','支付宝'),('wxpay','微信')]:
  method=dict(name=name,type=typ,gateway='https://merchant.example.test',pid='1001',secret='test-merchant-key',enabled=True,version=0)
  if typ=='alipay':method['callback_domain']='Notify.Example.Test/'
  a.call('/admin/payment-methods/0','PUT',method)
 methods=a.call('/payment-methods')[0]['items'];assert len(methods)==2 and 'test-merchant-key' not in json.dumps(methods);assert sql("SELECT bool_and(secret LIKE 'v1:%') FROM payment_methods")=='t';assert all(set(m)=={'id','name','type','fee_bps'} for m in stranger.call('/payment-methods')[0]['items'])
 credit(stranger,suid,350);o=order(stranger,pid);ch=stranger.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':methods[0]['id'],'use_balance':True})[0];assert ch['held_cents']==350 and ch['external_cents']==650 and stranger.call('/wallet')[0]['balance_cents']==0
 fields=dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(ch['url']).query))
 assert fields['notify_url']=='https://notify.example.test/payment/notify'
 assert fields['return_url']==origin+'/app/orders?payment=return' and fields['sign']==sign(fields,'test-merchant-key')
 stranger.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':methods[1]['id'],'use_balance':False},400);again=stranger.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':methods[0]['id'],'use_balance':False})[0];assert ch==again;stored=stranger.call('/orders')[0]['items'][0];assert stored['payment_method_id']==methods[0]['id'] and stored['external_cents']==650 and stored['balance_cents']==350
 v=notification(ch['url']);bad=dict(v,sign='0'*32);notify(bad,400);notify(notification(ch['url'],money='6.51'),400);notify(notification(ch['url'],pid='1002'),400)
 # A merchant-signed channel switch is allowed. Altering the type without
 # recomputing its signature must still fail (patch_workflows tests the former).
 alternate='wxpay' if v['type']=='alipay' else 'alipay'
 notify(dict(v,type=alternate),400);notify(notification(ch['url'],type='unsupported'),400);notify(v,400,duplicate=True)
 with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:list(pool.map(lambda _:notify(v),range(2)))
 assert sql(f"SELECT status FROM orders WHERE id={o['id']}")=='paid';assert sql(f"SELECT count(*) FROM grants WHERE user_id={suid} AND enabled")=='1';assert stranger.call('/wallet')[0]['balance_cents']==0
 passed('encrypted merchant settings, exact mixed payment, signed amount/type/merchant checks, duplicate-key rejection and concurrent callback idempotency')
 clear();credit(stranger,suid,350);o=order(stranger,pid);ch=stranger.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':methods[1]['id'],'use_balance':True})[0];assert dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(ch['url']).query))['type']=='wxpay';cancel(stranger,o);assert stranger.call('/wallet')[0]['balance_cents']==350;notify(notification(ch['url']));notify(notification(ch['url']));assert stranger.call('/wallet')[0]['balance_cents']==1000;assert sql(f"SELECT status FROM orders WHERE id={o['id']}")=='cancelled';assert sql(f"SELECT status FROM payment_attempts WHERE order_id={o['id']}")=='credited'
 assert dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(ch['url']).query))['notify_url']==origin+'/payment/notify'
 passed('WeChat mapping, cancelled balance release, late external payment credited exactly once without reopening subscription')
 # Frozen merchant snapshot remains valid after merchant configuration changes.
 o=order(stranger,pid);ch=stranger.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':methods[0]['id'],'use_balance':False})[0];m=methods[0];a.call('/admin/payment-methods/'+str(m['id']),'PUT',{k:m[k] for k in ['name','type','gateway','pid','enabled','version']}|{'secret':'changed-key'});notify(notification(ch['url']));assert sql(f"SELECT status FROM orders WHERE id={o['id']}")=='paid'
 passed('pending payment keeps immutable merchant snapshot across administrator credential rotation')
 # First-month coupon discounts only a prorated month of a multi-month purchase.
 now=datetime.datetime.now(datetime.timezone.utc);coupon=dict(code='FIRST50',name='首月半价',kind='first_month',discount_bps=5000,plan_ids=[pid],max_uses=1,per_user=1,starts_at=(now-datetime.timedelta(days=1)).isoformat(),expires_at=(now+datetime.timedelta(days=30)).isoformat(),enabled=True)
 a.call('/admin/coupons/0','PUT',coupon);c,cid=reg('coupon@example.test');q=c.call('/orders/quote','POST',{'plan_id':pid,'cycle':'quarterly','coupon':'FIRST50'})[0];assert q['discount_cents']==450 and q['amount_cents']==2250;buyer.call('/orders/quote','POST',{'plan_id':pid,'cycle':'monthly','coupon':'FIRST50'},400)
 credit(c,cid,10000);o=order(c,pid,'quarterly','FIRST50');d,did=reg('coupon-limit@example.test');d.call('/orders/quote','POST',{'plan_id':pid,'cycle':'monthly','coupon':'FIRST50'},400);cancel(c,o);o=order(d,pid,'monthly','FIRST50');cancel(d,o)
 a.call('/admin/coupons/0','PUT',coupon|{'code':'FOREVER20','name':'长期八折','kind':'recurring','discount_bps':2000,'max_uses':100});o=order(c,pid,'monthly','FOREVER20');assert o['amount_cents']==800;pay(c,o);o=order(c,pid);assert o['amount_cents']==800;pay(c,o)
 cc=next(v for v in a.call('/admin/coupons')[0]['items'] if v['code']=='FOREVER20');cp={k:v for k,v in cc.items() if k not in ['id','used']};a.call('/admin/coupons/'+str(cc['id']),'PUT',cp|{'enabled':False});assert c.call('/orders/quote','POST',{'plan_id':pid,'cycle':'monthly'})[0]['amount_cents']==1000;a.call('/admin/coupons/'+str(cc['id']),'PUT',cp)
 passed('first-month multi-period math, coupon reservations/cancellation, per-user eligibility and automatic recurring discount on renewal')
 # Plan change credit bounded by remaining paid time AND quota, and changing always clears usage.
 cfg=a.call('/operation-settings')[0];a.call('/operation-settings','PUT',{'version':cfg['version'],'config':cfg['config']|{'proration':True,'allow_rotate':False}});c.call('/subscription/rotate','POST',{},400)
 p2=a.call('/admin/plans','POST',dict(name='升级套餐',description='',price_cents=0,duration_days=30,traffic_bytes=3*1073741824,enabled=True,listed=True,prices={'monthly':3000,'reset':500},device_limit=0))[0]['id'];cg=c.call('/subscription')[0]['grant'];sql(f"UPDATE grants SET upload=10000 WHERE id={cg['id']}");q=c.call('/orders/quote','POST',{'plan_id':p2,'cycle':'monthly'})[0];assert 0<q['credit_cents']<1601;o=order(c,p2);pay(c,o);ng=c.call('/subscription')[0]['grant'];assert ng['plan_id']==p2 and ng['upload']==0 and ng['download']==0 and ng['quota_bytes']==3*1073741824
 passed('subscription rotation policy, paid-value proration and plan-change usage reset')
 # Per-node usage partitions and rate snapshots; reports for old grants never charge a replacement.
 clear();sid=n['n']['servers'][0];token=renew_enrollment(a,sid)['token'];headers={'Authorization':'Bearer '+token};node=n['n']['node'](sid,p2,'倍率测试',20501,multiplier=2.5);nid=a.call('/admin/nodes','POST',node)[0]['id'];config=a.call('/agent/config',headers=headers)[0];assert next(x for x in config['nodes'] if x['id']==nid)['multiplier_bps']==25000
 run=str(uuid.uuid4());usage={'run_id':run,'grant_id':ng['id'],'node_id':nid,'multiplier_bps':25000,'upload':101,'download':203};hb=dict(version='0.4.0',core_version='test',revision=config['revision'],running=True,error='',usage=[usage]);a.call('/agent/heartbeat','POST',hb,headers=headers);a.call('/agent/heartbeat','POST',hb,headers=headers);usage.update(upload=111,download=213);a.call('/agent/heartbeat','POST',hb,headers=headers);me=c.call('/subscription')[0];assert me['grant']['upload']==277 and me['grant']['download']==532;assert me['nodes'][0]['multiplier']==2.5 and set(me['nodes'][0])=={'id','name','online','protocol','multiplier'}
 day=c.call('/traffic')[0];assert sum(r['billed'] for r in day['items'])==809;assert sum(r['upload'] for r in day['items'])==111;a.call('/agent/device-admit','POST',{'grant_id':ng['id'],'node_id':nid,'ip':'203.0.113.101'},headers=headers);nd=next(x for x in a.call('/admin/nodes')[0]['items'] if x['id']==nid);assert nd['online_users']==1
 a.call('/admin/access-rules/0','PUT',{'name':'禁止 22','kind':'port','values':['22'],'node_ids':[nid],'enabled':True});a.call('/admin/access-rules/0','PUT',{'name':'测速','kind':'domain_suffix','values':['speedtest.net'],'node_ids':[],'enabled':True});cfg=a.call('/agent/config',headers=headers)[0];rules=next(v for v in cfg['nodes'] if v['id']==nid)['rules'];assert len(rules)==2 and {'kind':'port','values':['22']} in rules
 rank=a.call('/admin/overview?range=7d')[0];assert len(rank['nodes'])<=5 and len(rank['users'])<=5 and rank['income']['total']>0 and len(rank['trend'])==30
 # Historical server/node authorization permits delayed usage after moving a node.
 node['server_id']=n['n']['servers'][1];a.call('/admin/nodes/'+str(nid),'PUT',node);usage.update(upload=113,download=215);a.call('/agent/heartbeat','POST',hb,headers=headers)
 passed('per-node multiplier accounting, cumulative rounding, deduplication, daily traffic, online people, private node views, access-rule delivery and income/top-five reports')
 # Own-ticket authorization and safe text documents.
 tid=c.call('/tickets/0','POST',{'subject':'测试工单','body':'<script>alert(1)</script>'})[0]['id'];d.call('/tickets/'+str(tid),status=400);a.call('/tickets/'+str(tid),'POST',{'body':'管理员回复'});assert c.call('/tickets/'+str(tid))[0]['ticket']['status']=='answered';c.call('/tickets/'+str(tid),'POST',{'body':'谢谢','close':True});c.call('/tickets/'+str(tid),'POST',{'body':'不能回复关闭工单'},400)
 doc=a.call('/admin/documents/0','PUT',dict(title='草稿',body='<script>alert(1)</script>',published=False,sort_order=5))[0]['id']
 assert all(x['id']!=doc for x in c.call('/documents')[0]['items'])
 assert all('body' not in x for x in a.call('/documents')[0]['items'])
 Client().call('/documents/'+str(doc),status=401);c.call('/documents/'+str(doc),status=404)
 assert a.call('/documents/'+str(doc))[0]['body']=='<script>alert(1)</script>'
 a.call('/admin/documents/'+str(doc),'PUT',dict(title='发布文档',body='安全纯文本',published=True,sort_order=5))
 listed=c.call('/documents')[0]['items'];assert any(x['id']==doc for x in listed) and all('body' not in x for x in listed)
 assert c.call('/documents/'+str(doc))[0]['body']=='安全纯文本'
 c.call('/documents/9223372036854775807',status=404)
 passed('document summaries exclude bodies; lazy details enforce login and draft visibility')
 passed('ticket ownership, administrator replies/closure and draft document isolation')
 # Change-email codes are purpose- and user-bound, always required independently of registration setting.
 savecfg(a,disallow_alias=True,email_whitelist=['example.test']);anon=Client();anon.call('/register','POST',{'email':'alias+one@example.test','name':'别名','password':'Alias-password-2026'},400);anon.call('/register','POST',{'email':'not@allowed.test','name':'域名','password':'Alias-password-2026'},400)
 sql(f"UPDATE users SET email='legacy+tag@example.test' WHERE id={did}");anon.call('/register','POST',{'email':'legacy@example.test','name':'别名重复','password':'Alias-password-2026'},400)
 code='928357';email='changed@example.test';key=state['env']['ASTRIVA_DATA_KEY'];digest=hashlib.sha256((key+':change:'+str(cid)+':'+email+':'+code).encode()).hexdigest();sql(f"INSERT INTO email_changes(user_id,email,code_hash,expires_at) VALUES({cid},'{email}',decode('{digest}','hex'),now()+interval '10 minutes')");c.call('/email/change','POST',{'email':email,'password':'Operations-password-2026','code':'000000'},400);c.call('/email/change','POST',{'email':email,'password':'Operations-password-2026','code':code});c.call('/me',status=401);c.login(email,'Operations-password-2026');c.call('/email/change','POST',{'email':email,'password':'Operations-password-2026','code':code},400)
 a.call('/admin/mail-templates/verification','PUT',{'subject':'验证码','body':'没有代码','enabled':True},400);templates=a.call('/admin/mail-templates')[0]['items'];assert {t['kind'] for t in templates}=={'verification','notice','expiry','traffic','login','ticket_reply','password_reset','auto_renew_success','auto_renew_attention','email_login','telegram_unlink'}
 passed('alias/whitelist enforcement, mandatory purpose-bound email-change verification, session revocation and mail template validation')
 # Force a scheduled period boundary, then restart worker for deterministic reset test.
 old=c.call('/subscription')[0]['grant'];sql(f"UPDATE grants SET reset_anchor=now()-interval '2 months',next_reset_at=now()-interval '1 second' WHERE id={old['id']}");state['process'].terminate();state['process'].wait(timeout=10);start();c.login(email,'Operations-password-2026')
 for _ in range(40):
  g=c.call('/subscription')[0]['grant']
  if g['id']!=old['id']:break
  time.sleep(.2)
 assert g['id']!=old['id'] and g['upload']==0 and g['expires_at']==old['expires_at'];assert sql(f"SELECT enabled FROM grants WHERE id={old['id']}")=='f'
 passed('scheduled monthly reset creates a separate quota period and preserves expiration')
 print('Operations test artifacts:',root,flush=True)
finally:
 if state.get('process') and state['process'].poll() is None:state['process'].terminate();state['process'].wait(timeout=10)
