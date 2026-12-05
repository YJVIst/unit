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
    def add_node():
        i=len(nodes)
        sid=admin.call('/admin/servers','POST',dict(name='Metered '+str(i)))[0]['id']
        headers.append({'Authorization':'Bearer '+renew(admin,sid)['token']})
        nodes.append(admin.call('/admin/nodes','POST',dict(name='Metered node '+str(i),server_id=sid,address='127.0.0.1',port=21000+i,
            sni='node.example.test',cert_mode='self_signed',cert_domain='node.example.test',insecure=False,enabled=True,plan_ids=[pid],multiplier=2 if i==1 else 1))[0]['id'])
        runs.append(key())
        return i
    for _ in range(2):
        add_node()
    def config(i):
        return Client().call('/agent/config',headers=headers[i])[0]['nodes'][0]['users']
    def report(i,grant,up,down=0):
        usage=dict(grant_id=grant,node_id=nodes[i],run_id=runs[i],upload=up,download=down,multiplier_bps=20000 if i==1 else 10000)
        Client().call('/agent/heartbeat','POST',dict(version='test',core_version='test',revision='',running=True,error='',usage=[usage]),headers=headers[i])
    def admission(grant,allowed):
        device=dict(grant_id=grant,node_id=nodes[0],ip='192.0.2.24')
        assert Client().call('/agent/device-admit','POST',device,headers=headers[0])[0]['allowed']==allowed
        assert (Client().call('/agent/devices','POST',dict(devices=[device]),headers=headers[0])[0]['denied']==[])==allowed
    def batch_reporters(grant):
        reporters=[add_node() for _ in range(4)]
        assert all(config(i)[0]['grant_id']==grant for i in reporters)
        return reporters
    def cent_reports(grant,reporters):
        counters=[0]*len(reporters)
        previous=0
        for cents in range(1,101):
            slot=(cents-1)%len(reporters)
            total=(cents*GB+99)//100
            counters[slot]+=total-previous
            report(reporters[slot],grant,counters[slot])
            previous=total
            yield cents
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
    def edit_balance(cents, plan_id=pid, expected=None, status=200):
        u=admin.call('/admin/users/'+str(uid))[0]
        admin.call('/admin/users/'+str(uid),'PUT',dict(name=u['name'],email=u['email'],inviter_email='',role=u['role'],
                   enabled=u['enabled'],balance_cents=cents,expected_balance_cents=expected,plan_id=plan_id,version=u['edit_version']),status)
    edit_balance(0)
    assert get()['grant']['metered_paused'] and not config(0)
    edit_balance(650)
    restored=get()['grant']
    assert restored['id']!=staff_grant and config(0)[0]['grant_id']==restored['id']
    admin.call('/admin/plans/'+str(pid),'PUT',body | dict(version=catalog()['version'],metered_rate=200,enabled=False))
    assert not get()['nodes'] and not config(0)
    user.call('/subscription/metered','POST',dict(expected_grant=restored['id']))
    passed('admin assignment, delisting, wallet edits, service disable and user cancellation')

    # One yuan is the posting threshold. The package minimum governs activation
    # and resumption only. All amounts in the following checks are wallet cents.
    def bytes_for(cents):
        return (cents*GB+99)//100
    def ledger_count():
        return int(sql(f"SELECT count(*) FROM balance_ledger WHERE user_id={uid} AND kind='metered_usage'"))
    def check_wallet(available,pending):
        wallet=user.call('/wallet')[0]
        assert (wallet['balance_cents'],wallet['metered_pending_cents'])==(available,pending), wallet
        assert get()['balance_cents']==available
        assert int(sql(f'SELECT balance_cents FROM users WHERE id={uid}'))==available+pending
    def browser_check(*args):
        if os.environ.get('ASTRIVA_TEST_BROWSER')=='1':
            subprocess.run(['node',str(Path(__file__).with_name('metered-plans-browser.mjs')),*args],
                           env={**env,'METERED_TEST_ADMIN':secret,'METERED_TEST_BUYER':password},check=True)

    edit_balance(30,plan_id=None)
    admin.call('/admin/plans/'+str(pid),'PUT',body | dict(version=catalog()['version']))
    select(status=400)
    admin.call('/admin/plans/'+str(pid),'PUT',body | dict(version=catalog()['version'],metered_min=1))
    select()
    small=get()['grant']['id']
    config(0)
    entries=ledger_count()
    report(0,small,bytes_for(12))
    check_wallet(18,12)
    assert ledger_count()==entries
    admission(small,True)
    browser_check('low-balance')
    process.terminate();process.wait(timeout=10);start()
    report(0,small,bytes_for(12))
    report(0,small,bytes_for(2))
    check_wallet(18,12)
    report(0,small,bytes_for(31))
    check_wallet(0,0)
    assert ledger_count()==entries+1
    assert int(sql(f"SELECT delta_cents FROM balance_ledger WHERE user_id={uid} AND kind='metered_usage' ORDER BY id DESC LIMIT 1"))==-30
    admission(small,False)
    assert not config(0) and get()['grant']['metered_paused']
    edit_balance(1)
    cent=get()['grant']['id']
    assert cent!=small and config(0)[0]['grant_id']==cent
    report(0,small,GB)
    report(0,cent,GB//200)
    check_wallet(1,0)
    admission(cent,True)
    report(0,cent,bytes_for(1))
    check_wallet(0,0)
    admission(cent,False)
    passed('30-cent and 1-cent wallets, restart with pending usage, exact exhaustion, overshoot cap, stale reports and minimum for activation')

    topup(300)
    active=get()['grant']['id']
    assert config(0)[0]['grant_id']==active
    batch=cent_reports(active,batch_reporters(active))
    entries=ledger_count()
    wallet_version=sql(f"SELECT xmin FROM users WHERE id={uid}")
    for cents in range(1,100):
        assert next(batch)==cents
    check_wallet(201,99)
    assert ledger_count()==entries and sql(f"SELECT xmin FROM users WHERE id={uid}")==wallet_version
    assert next(batch)==100
    check_wallet(200,0)
    assert ledger_count()==entries+1
    sources=json.loads(sql(f"SELECT metered_sources FROM balance_ledger WHERE user_id={uid} AND kind='metered_usage' ORDER BY id DESC LIMIT 1"))
    assert sources==[dict(grant_id=active,rate=100,bytes=GB)]
    passed('100 consecutive one-cent heartbeats produce one wallet posting and one ledger row')

    report(0,active,bytes_for(10))
    edit_balance(220,expected=200,status=400)
    check_wallet(190,10)
    edit_balance(200,expected=200)
    check_wallet(190,0)
    report(0,active,bytes_for(15))
    topup(300)
    check_wallet(485,0)
    user.call('/subscription/metered','POST',dict(expected_grant=active))
    select()
    second=get()['grant']['id']
    assert config(0)[0]['grant_id']==second
    entries=ledger_count()
    report(0,active,bytes_for(65))
    report(0,second,GB//2)
    check_wallet(385,0)
    assert ledger_count()==entries+1
    sources=json.loads(sql(f"SELECT metered_sources FROM balance_ledger WHERE user_id={uid} AND kind='metered_usage' ORDER BY id DESC LIMIT 1"))
    assert [s['grant_id'] for s in sources]==[active,second]
    passed('admin stale edits, credits, and late reports across two grants preserve the actual available balance')

    edit_balance(150)
    report(0,second,GB*3//4+bytes_for(5))
    check_wallet(120,30)
    order=user.call('/orders','POST',dict(plan_id=fixed,cycle='monthly',idempotency=key()))[0]
    user.call('/orders/'+str(order['id'])+'/pay','POST',{},400)
    user.call('/orders/'+str(order['id'])+'/cancel','POST',{})
    check_wallet(120,30)
    sql(f"UPDATE grants SET metered_last_usage=now()-interval '6 minutes' WHERE id={second}")
    deadline=time.monotonic()+40
    while user.call('/wallet')[0]['metered_pending_cents'] and time.monotonic()<deadline:
        time.sleep(.5)
    check_wallet(120,0)
    report(0,second,GB)
    user.call('/subscription/metered','POST',dict(expected_grant=second))
    check_wallet(100,0)
    topup(300)
    passed('wallet purchase cannot spend pending usage, idle settlement closes small charges and stopping settles the last tail')

    security=admin.call('/admin/security-settings')[0]
    security['config'].update(withdrawal_enabled=True,withdrawal_methods=['alipay'])
    admin.call('/admin/security-settings','PUT',dict(config=security['config'],version=security['version']))
    select()
    last=get()['grant']['id']
    assert config(0)[0]['grant_id']==last
    report(0,last,bytes_for(11))
    withdrawal=dict(method='alipay',destination='13800138000',chain='',idempotency=key())
    user.call('/wallet/withdraw','POST',withdrawal | dict(expected_cents=400),400)
    hold=user.call('/wallet/withdraw','POST',withdrawal | dict(expected_cents=389))[0]
    assert hold['amount_cents']==389 and get()['grant']['metered_paused']
    check_wallet(0,0)
    admin.call('/admin/withdrawals/'+str(hold['id']),'POST',dict(status='rejected',reason='fixture',reference=''))
    check_wallet(389,0)
    user.call('/subscription/metered','POST',dict(expected_grant=get()['grant']['id']))
    passed('withdrawal excludes pending usage, pauses at zero and restores only the held amount on rejection')
    browser_check()
finally:
    if process and process.poll() is None: process.terminate();process.wait(timeout=10)
    log.close()
