#!/usr/bin/env python3
"""Loopback-only test with the real agent, both engines, client, panel and PostgreSQL."""
from pathlib import Path
exec(compile(Path(__file__).with_name('xray.py').read_text().split('\ntry:\n',1)[0],'<rate-test-fixture>','exec'))
from enrollment import renew
import uuid
try:
    start();a=Client();a.login(email,secret);u=Client();pw='Scheduled-test-password-2026'
    uid=u.call('/register','POST',dict(email='rates@example.test',name='Rate Test',password=pw),201)[0]['user']['id'];u.login('rates@example.test',pw)
    plan=a.call('/admin/plans','POST',dict(name='Rates',description='',price_cents=0,metered_rate=10000,metered_min=100,prices={},traffic_bytes=1,enabled=True))[0]['id']
    sid=a.call('/admin/servers','POST',dict(name='Rate isolated'))[0]['id']
    config=renew(a,sid);headers={'Authorization':'Bearer '+config['token']}
    sql(f"UPDATE servers SET core_version='1.14.4-yjunit.5',agent_version='0.10.1',xray_version='Xray 26.10.29-yjunit.1' WHERE id={sid}")
    base=dict(protocol='vless',protocol_options={},name='rates-singbox',server_id=sid,address='127.0.0.1',port=25100,enabled=True,plan_ids=[plan],multiplier=1.5,cert_mode='self_signed',cert_domain='node.example.test',sni='node.example.test',insecure=False)
    specs={}
    for i in range(2):
        body={**base,'multiplier':2 if i else 1.5,'name':'rates-xray' if i else 'rates-singbox','port':25100+i,'protocol_options':{'transport':'xhttp'} if i else {}}
        nid=a.call('/admin/nodes','POST',body)[0]['id'];specs[nid]=body

    order=u.call('/wallet/topup','POST',dict(amount_cents=1000,idempotency=str(uuid.uuid4())))[0]
    a.call('/admin/orders/'+str(order['id'])+'/settle','POST',dict(status='paid',reason='Engine isolation test',reference=str(uuid.uuid4()),external_cents=1000))
    grant=a.call('/admin/grants','POST',dict(user_id=uid,plan_id=plan))[0]['id']
    sub=lambda:u.call('/subscription')[0]
    outs={o['tag']:o for o in getsub(sub()['url'],'xray')['outbounds'] if o['protocol']!='freedom'}
    config.update(controller=os.environ['ASTRIVA_TEST_AGENT_ORIGIN'],core_path=os.environ['ASTRIVA_TEST_CORE'],xray_path=core,data_dir=str(root/'agent-data'),stats_port=19091)
    file=root/'agent.json';file.write_text(json.dumps(config));file.chmod(0o600)
    busy=socket.socket()
    busy.bind(('0.0.0.0',25101));busy.listen()
    lf=(root/'agent.log').open('w');ap=subprocess.Popen([agent,'--config',str(file)],stdout=lf,stderr=lf);processes.append(ap)
    echo=http.server.ThreadingHTTPServer((destination,18994),Echo);threading.Thread(target=echo.serve_forever,daemon=True).start()
    def health():
        s=next(x for x in a.call('/admin/servers')[0]['items'] if x['id']==sid)
        return (s.get('engine_report') or {}).get('states',{})
    def wait(predicate,label):
        for _ in range(160):
            assert ap.poll() is None
            if predicate():return
            time.sleep(.25)
        raise AssertionError((label,health()))
    def pids():
        children=set()
        for task in Path(f'/proc/{ap.pid}/task').glob('*/children'):
            children.update(task.read_text().split())
        return {Path(f'/proc/{pid}/exe').resolve().name: int(pid) for pid in children if Path(f'/proc/{pid}/exe').exists()}
    sing=Path(config['core_path']).name
    xr=Path(core).name
    def state(engine):
        return health().get(engine,{}).get('state')
    def counts(node):
        return list(map(int,sql(f"SELECT coalesce(sum(upload),0),coalesce(sum(download),0) FROM usage_cursors WHERE grant_id={grant} AND node_id={node}").split('|')))
    def exact():
        up,down,raw_up,raw_down,balance,remainder,charges=map(int,sql(f'''SELECT g.upload,g.download,
         (SELECT sum(upload*multiplier_bps/10000) FROM usage_cursors WHERE grant_id=g.id),
         (SELECT sum(download*multiplier_bps/10000) FROM usage_cursors WHERE grant_id=g.id),
         available_balance(u),u.metered_remainder,
         (SELECT coalesce(-sum(delta_cents),0) FROM balance_ledger WHERE user_id=u.id AND kind='metered_usage')
         FROM grants g JOIN users u ON u.id=g.user_id WHERE g.id={grant}''').split('|'))
        assert up==raw_up and down==raw_down and up>0 and down>0
        cost=(up+down)*10000//(1024**3)
        assert 1000-balance==cost and charges<=cost and cost-charges<100,(balance,charges,cost)
        print('PASS cumulative weighted upload/download, wallet cents, posted cents:',up,down,cost,charges,flush=True)
    def transfer(i):
        node=list(specs)[i];before=counts(node)
        probe([outs[specs[node]['name']]])
        def reported():
            after=counts(node)
            return after[0]-before[0]>=131072 and after[1]-before[1]>=262144
        wait(reported,'both traffic counters')
        exact()
    wait(lambda:state('sing-box')=='running' and state('Xray')=='failed','one port busy')
    first=pids()[sing]
    transfer(0)
    busy.close()
    wait(lambda:state('Xray')=='running','automatic recovery')
    assert pids()[sing]==first
    transfer(1)
    passed('port collision isolated, sibling PID preserved, automatic retry and both directions metered')
    def restart(engine,exe,other):
        before=pids()
        status=health()[engine]
        a.call(f'/admin/servers/{sid}/restart-engine','POST',dict(engine=engine,restart=status['restart']))
        wait(lambda:health().get(engine,{}).get('restart')==status['restart']+1 and state(engine)=='running','targeted restart')
        assert pids()[exe]!=before[exe] and pids()[other]==before[other]
    restart('Xray',xr,sing)
    transfer(1)
    restart('sing-box',sing,xr)
    transfer(0)
    before=pids()
    os.kill(before[xr],9)
    transfer(0)
    wait(lambda:pids().get(xr,0) not in (0,before[xr]) and state('Xray')=='running','child exit')
    assert pids()[sing]==before[sing]
    for i in [1,0,1,0,1,0,1,0,1,0,1]:
        transfer(i)
    passed('isolated manual restarts and exit recovery, cumulative counters across run IDs')
    expected=sub()['protection']['today_cents']
    u.call('/subscription/metered/limits','POST',dict(expected_grant=grant,version=0,daily_cents=expected+1,monthly_cents=0,alert_cents=0))
    probe([outs['rates-singbox']])
    wait(lambda:sub()['grant']['metered_limit']=='daily','limit hit')
    assert sub()['balance_cents']==1000-expected-1
    # The managed sing-box listener may be kept ready without users.
    wait(lambda:state('Xray')=='idle','grant removed from Xray')
    for name in ['rates-singbox','rates-xray']:
        probe([outs[name]],ok=False)
    assert sub()['balance_cents']==1000-expected-1
    assert all(not n['users'] for n in a.call('/agent/config',headers=headers)[0]['nodes'])
    passed('real traffic hit remaining one cent, exactly one cent charged, every engine revoked')
    echo.shutdown()
finally:
    for p in processes:
        if p.poll() is None:p.terminate();p.wait(timeout=10)
    if process and process.poll() is None:process.terminate();process.wait(timeout=10)
