#!/usr/bin/env python3
"""Isolated PostgreSQL financial and regex regression, includes previous suites."""
import runpy,pathlib,uuid,concurrent.futures,json
n=runpy.run_path(str(pathlib.Path(__file__).with_name('operations.py')))
for key in ['sql','Client','state','start','passed','root','scope','savecfg','edit']:globals()[key]=n[key]
try:
 state['log']=(root/'wallet-server.log').open('w');start();sql('DELETE FROM rate_limits;');a=Client();a.login(scope['email'],scope['secret']);savecfg(a,email_verification=False,invite_required=False,email_whitelist=[],disallow_alias=False,smtp_host='',withdrawal_enabled=False,withdrawal_methods=[])
 user=Client();uid=user.call('/register','POST',{'email':'wallet@example.test','name':'钱包测试','password':'Wallet-password-2026'},201)[0]['user']['id'];user.login('wallet@example.test','Wallet-password-2026');other=Client();other.call('/register','POST',{'email':'wallet-other@example.test','name':'钱包隔离','password':'Wallet-password-2026'},201);other.login('wallet-other@example.test','Wallet-password-2026')
 def credit(cents):a.call('/admin/users/'+str(uid),'PUT',edit(a,uid,balance_cents=cents))
 def topup(amount=500):return user.call('/wallet/topup','POST',{'amount_cents':amount,'idempotency':str(uuid.uuid4())})[0]
 user.call('/wallet/topup','POST',{'amount_cents':299,'idempotency':str(uuid.uuid4())},400);user.call('/wallet/topup','POST',{'amount_cents':300.01,'idempotency':str(uuid.uuid4())},422)
 o=topup();user.call('/orders/'+str(o['id'])+'/pay','POST',{},400);credit(1000)
 methods=a.call('/payment-methods')[0]['items'];method=next(m for m in methods if m['type']=='wxpay');checkout=user.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':method['id'],'use_balance':True})[0];assert checkout['held_cents']==0 and checkout['external_cents']==500
 v=n['notification'](checkout['url']);n['notify'](v);n['notify'](v);assert user.call('/wallet')[0]['balance_cents']==1500;assert user.call('/subscription')[0]['grant'] is None
 passed('topup minimum/integer money, external-only payment, callback credits exactly once and does not modify subscriptions')
 credit(1234);b={'method':'alipay','destination':'13800138000','chain':'','expected_cents':1234,'idempotency':str(uuid.uuid4())};user.call('/wallet/withdraw','POST',b,400);savecfg(a,withdrawal_enabled=True,withdrawal_methods=['alipay','usdt']);user.call('/wallet/withdraw','POST',b|{'destination':'bad'},400);user.call('/wallet/withdraw','POST',b|{'expected_cents':1233},400)
 def withdraw(_):return user.call('/wallet/withdraw','POST',b)[0]
 with concurrent.futures.ThreadPoolExecutor(max_workers=6) as p:ws=list(p.map(withdraw,range(6)))
 w=ws[0];assert all(x['id']==w['id'] for x in ws) and user.call('/wallet')[0]['balance_cents']==0
 assert user.call('/tickets/'+str(w['ticket_id']))[0]['withdrawal']['amount_cents']==1234;other.call('/tickets/'+str(w['ticket_id']),status=400)
 user.call('/admin/withdrawals/'+str(w['id']),'POST',{'status':'paid','reason':'test','reference':'tx'},403)
 reject={'status':'rejected','reason':'收款账户不符合要求','reference':''};a.call('/admin/withdrawals/'+str(w['id']),'POST',reject);a.call('/admin/withdrawals/'+str(w['id']),'POST',reject);assert user.call('/wallet')[0]['balance_cents']==1234
 b.update(idempotency=str(uuid.uuid4()),method='usdt',destination='T111111111111111111111111111111111',chain='TRC20');w=user.call('/wallet/withdraw','POST',b)[0];credit(200);paid={'status':'paid','reason':'实际支付 1.7 USDT，示例测试凭证','reference':'fixture-chain-transaction'};a.call('/admin/withdrawals/'+str(w['id']),'POST',paid);a.call('/admin/withdrawals/'+str(w['id']),'POST',paid);a.call('/admin/withdrawals/'+str(w['id']),'POST',reject,400);assert user.call('/wallet')[0]['balance_cents']==200
 passed('withdrawal feature gates, destination validation, stale-balance protection, concurrent idempotency, ticket isolation, reject/refund and manual paid settlement')
 o=topup(600);ch=user.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':method['id'],'use_balance':False})[0];settle={'status':'paid','reason':'商户账单核验完成','reference':'fixture-manual','external_cents':600}
 user.call('/admin/orders/'+str(o['id'])+'/settle','POST',settle,403);a.call('/admin/orders/'+str(o['id'])+'/settle','POST',settle|{'external_cents':601},400)
 with concurrent.futures.ThreadPoolExecutor(max_workers=6) as p:list(p.map(lambda _:a.call('/admin/orders/'+str(o['id'])+'/settle','POST',settle),range(6)))
 assert user.call('/wallet')[0]['balance_cents']==800;n['notify'](n['notification'](ch['url']));n['notify'](n['notification'](ch['url']));assert user.call('/wallet')[0]['balance_cents']==800
 o=topup(300);a.call('/admin/orders/'+str(o['id'])+'/settle','POST',{'status':'cancelled','reason':'用户取消充值订单','external_cents':0});assert user.call('/wallet')[0]['balance_cents']==800
 passed('manual order amount/role checks, concurrent settlement and later real-format signed callback never double-credit')
 for kind,values in [('domain_regex',[r'(.*\.|)(example|test)\.(org|com|net)']),('payload_regex',[r'(torrent|\.torrent|peer_id=|announce|info_hash|get_peers|find_node|BitTorrent|announce_peer|protocol|announce\.php\?passkey=)','BitTorrent protocol'])]:
  a.call('/admin/access-rules/0','PUT',{'name':'正则规则 '+kind,'kind':kind,'values':values,'node_ids':[],'enabled':True});assert next(x for x in a.call('/admin/access-rules')[0]['items'] if x['name']=='正则规则 '+kind)['values']==values
 a.call('/admin/access-rules/0','PUT',{'name':'无效正则','kind':'payload_regex','values':['[bad'],'node_ids':[],'enabled':True},400)
 passed('domain and payload regex persistence preserves case, backslashes and syntax validation')
 print('Wallet test artifacts:',root,flush=True)
finally:
 if state.get('process') and state['process'].poll() is None:state['process'].terminate();state['process'].wait(timeout=10)
