#!/usr/bin/env python3
"""Exercise wallet settlement and node admission against an isolated controller and PostgreSQL."""
from pathlib import Path
import uuid
from enrollment import renew

exec(compile(Path(__file__).with_name('api.py').read_text().split('\ntry:\n', 1)[0], '<api fixture>', 'exec'))

GB = 1024**3
def key():
    return str(uuid.uuid4())

try:
    start()
    admin, user = Client(), Client()
    admin.login(email, secret)
    password = 'Metered-test-password-2026'
    address = 'usage@example.test'
    uid = user.call('/register', 'POST', dict(email=address, name='Metered user', password=password), 201)[0]['user']['id']
    user.login(address, password)
    body = dict(name='按量验收', description='', price_cents=0, traffic_bytes=1, enabled=True,
                metered_rate=100, metered_min=500, prices={})
    def plan_create(fields, status=200):
        return admin.call('/admin/plans', 'POST', fields, status)[0]
    for fields in [dict(prices={'monthly':0}), dict(renewals_paused=True), dict(metered_min=0), dict(metered_rate=-1)]:
        plan_create(body | fields, 400)
    pid = plan_create(body)['id']
    fixed = plan_create(body | dict(name='固定套餐', metered_rate=0, metered_min=0, traffic_bytes=GB, prices={'monthly':125,'one_time':250}))['id']
    get = lambda: user.call('/subscription')[0]
    def catalog():
        return next(p for p in admin.call('/admin/plans')[0]['items'] if p['id']==pid)
    def select(expected=None, status=200, version=None):
        user.call('/subscription/metered','POST',dict(plan_id=pid, version=version or catalog()['version'], expected_grant=expected),status)
    def topup(amount):
        order=user.call('/wallet/topup','POST',dict(amount_cents=amount,idempotency=key()))[0]
        admin.call('/admin/orders/'+str(order['id'])+'/settle','POST',dict(status='paid',reason='Metered integration test',reference=key(),external_cents=amount))
    def balance():
        return user.call('/wallet')[0]['balance_cents']
    select(status=400)
    topup(500)
    pending=user.call('/orders','POST',dict(plan_id=fixed,cycle='monthly',idempotency=key()))[0]
    select(status=400)
    user.call('/orders/'+str(pending['id'])+'/cancel','POST',{})
    select()
    gid=get()['grant']['id']
    assert balance()==500 and get()['grant']['quota_bytes'] is None
    select(status=400)
    for cycle in ('one_time','monthly','reset'):
        user.call('/orders','POST',dict(plan_id=pid,cycle=cycle,idempotency=key(),coupon='test'),400)
    admin.call('/admin/plans/'+str(pid),'PUT',body | dict(version=catalog()['version'],metered_rate=200),200)
    assert get()['grant']['metered_rate']==100 and catalog()['metered_rate']==200
    passed('minimum balance, stale activation, pending orders, rate snapshot and incompatible billing cycles')
    nodes,headers,runs=[],[],[]
    for i in range(2):
        sid=admin.call('/admin/servers','POST',dict(name='Metered '+str(i)))[0]['id']
        headers.append({'Authorization':'Bearer '+renew(admin,sid)['token']})
        nodes.append(admin.call('/admin/nodes','POST',dict(name='Metered node '+str(i),server_id=sid,address='127.0.0.1',port=21000+i,
            sni='node.example.test',cert_mode='self_signed',cert_domain='node.example.test',insecure=False,enabled=True,plan_ids=[pid],multiplier=2 if i else 1))[0]['id'])
        runs.append(key())
    def config(i):
        return Client().call('/agent/config',headers=headers[i])[0]['nodes'][0]['users']
    def report(i,grant,up,down=0):
        usage=dict(grant_id=grant,node_id=nodes[i],run_id=runs[i],upload=up,download=down,multiplier_bps=20000 if i else 10000)
        Client().call('/agent/heartbeat','POST',dict(version='test',core_version='test',revision='',running=True,error='',usage=[usage]),headers=headers[i])
    def admission(grant,allowed):
        device=dict(grant_id=grant,node_id=nodes[0],ip='192.0.2.24')
        assert Client().call('/agent/device-admit','POST',device,headers=headers[0])[0]['allowed']==allowed
        assert (Client().call('/agent/devices','POST',dict(devices=[device]),headers=headers[0])[0]['denied']==[])==allowed
    assert all(config(i)[0]['grant_id']==gid for i in range(2))
    admission(gid,True)
    report(0,gid,GB//128)
    assert balance()==500
    report(0,gid,GB//64)
    assert balance()==499
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        list(pool.map(lambda i: report(i,gid,GB//2,GB//2),[0,1,1,0]))
    assert balance()==200 and get()['grant']['metered_paused']==False
    report(1,gid,1)
    assert balance()==200
    passed('fractional cents, both directions, 2x node multiplier, concurrent reports, duplicates and regressing counters')
    report(0,gid,20*GB)
    assert balance()==0 and get()['grant']['metered_paused'] and not get()['nodes']
    assert all(not config(i) for i in range(2))
    admission(gid,False)
    url=get()['url']
    try: urllib.request.urlopen(url,timeout=5); raise AssertionError('suspended subscription accepted')
    except urllib.error.HTTPError as error: assert error.code==403
    topup(300)
    assert get()['grant']['metered_paused'] and not config(0)
    topup(300)
    resumed=get()['grant']
    assert resumed['id']!=gid and resumed['metered_rate']==100 and not resumed['metered_paused']
    assert all(config(i)[0]['grant_id']==resumed['id'] for i in range(2))
    report(0,gid,40*GB)
    assert balance()==600
    admission(gid,False)
    admission(resumed['id'],True)
    report(0,resumed['id'],GB)
    assert balance()==500
    assert int(sql(f"SELECT -sum(delta_cents) FROM balance_ledger WHERE user_id={uid} AND kind='metered_usage'"))==600
    passed('zero balance revokes both nodes, device admissions and subscriptions; only sufficient top-ups resume; old reports cannot debit recharged funds')
    order=user.call('/orders','POST',dict(plan_id=fixed,cycle='one_time',idempotency=key()))[0]
    user.call('/orders/'+str(order['id'])+'/pay','POST',{})
    assert get()['grant']['plan_id']==fixed and get()['grant']['one_time'] and balance()==250
    report(0,resumed['id'],2*GB)
    assert balance()==150 and get()['grant']['upload']==0
    select(get()['grant']['id'],400)
    topup(500)
    select(get()['grant']['id'])
    latest=get()['grant']
    assert latest['metered_rate']==200 and balance()==650
    user.call('/subscription/metered','POST',dict(expected_grant=latest['id']))
    assert get()['grant'] is None
    passed('switch to fixed one-time, settle late traffic at original rate, switch back under new terms and manually stop')
    current_version = catalog()['version']
    admin.call('/admin/plans/'+str(pid),'PUT',body | dict(version=current_version, metered_rate=200, listed=False))
    select(status=400)
    staff_grant=admin.call('/admin/grants','POST',dict(user_id=uid,plan_id=pid))[0]['id']
    assert get()['grant']['id']==staff_grant and config(0)[0]['grant_id']==staff_grant
    def edit_balance(cents):
        u=admin.call('/admin/users/'+str(uid))[0]
        admin.call('/admin/users/'+str(uid),'PUT',dict(name=u['name'],email=u['email'],inviter_email='',role=u['role'],
                   enabled=u['enabled'],balance_cents=cents,plan_id=pid,version=u['edit_version']))
    edit_balance(0)
    assert get()['grant']['metered_paused'] and not config(0)
    edit_balance(650)
    restored=get()['grant']
    assert restored['id']!=staff_grant and config(0)[0]['grant_id']==restored['id']
    admin.call('/admin/plans/'+str(pid),'PUT',body | dict(version=catalog()['version'],metered_rate=200,enabled=False))
    assert not get()['nodes'] and not config(0)
    user.call('/subscription/metered','POST',dict(expected_grant=restored['id']))
    passed('admin assignment, delisting, wallet edits, service disable and user cancellation')
    if os.environ.get('ASTRIVA_TEST_BROWSER') == '1':
        subprocess.run(['node',str(Path(__file__).with_name('metered-plans-browser.mjs'))],
                       env={**env,'METERED_TEST_ADMIN':secret,'METERED_TEST_BUYER':password},check=True)
finally:
    if process and process.poll() is None: process.terminate();process.wait(timeout=10)
    log.close()
