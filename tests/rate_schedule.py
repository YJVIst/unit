#!/usr/bin/env python3
"""Targeted rate schedule integration: real PostgreSQL, Rust agent and both cores."""
from pathlib import Path
exec(compile(Path(__file__).with_name('xray.py').read_text().split('\ntry:\n',1)[0],'<rate-test-fixture>','exec'))
from enrollment import renew
import uuid
try:
    start();a=Client();a.login(email,secret);u=Client();pw='Scheduled-test-password-2026'
    uid=u.call('/register','POST',dict(email='rates@example.test',name='Rate Test',password=pw),201)[0]['user']['id'];u.login('rates@example.test',pw)
    plan=a.call('/admin/plans','POST',dict(name='Rates',description='',price_cents=900,duration_days=30,traffic_bytes=1024**3,enabled=True))[0]['id']
    sid=a.call('/admin/servers','POST',dict(name='Rate isolated'))[0]['id']
    config=renew(a,sid);headers={'Authorization':'Bearer '+config['token']}
    sql(f"UPDATE servers SET core_version='1.14.4-yjunit.5',agent_version='0.10.1',xray_version='Xray 26.10.29-yjunit.1' WHERE id={sid}")
    base=dict(protocol='vless',protocol_options={},name='rates-singbox',server_id=sid,address='127.0.0.1',port=25100,enabled=True,plan_ids=[plan],multiplier=1.5,cert_mode='self_signed',cert_domain='node.example.test',sni='node.example.test',insecure=False)
    specs={}
    for i in range(2):
        body={**base,'name':'rates-xray' if i else 'rates-singbox','port':25100+i,'protocol_options':{'transport':'xhttp'} if i else {}}
        nid=a.call('/admin/nodes','POST',body)[0]['id'];specs[nid]=body
    nid=next(iter(specs))
    for windows in [[dict(start='22:00',end='06:00',multiplier_bps=5000),dict(start='05:00',end='07:00',multiplier_bps=0)],[dict(start='00:00',end='00:00',multiplier_bps=1)],[dict(start='24:00',end='06:00',multiplier_bps=1)],[],[dict(start='00:00',end='06:00',multiplier_bps=1000001)]]:
        a.call('/admin/nodes/'+str(nid),'PUT',{**specs[nid],'rate_schedule':dict(enabled=True,windows=windows)},400)
    schedule=dict(enabled=True,windows=[dict(start='22:00',end='06:00',multiplier_bps=5000)])
    sql(f"UPDATE servers SET agent_version='0.10.0' WHERE id={sid}")
    a.call('/admin/nodes/'+str(nid),'PUT',{**specs[nid],'rate_schedule':schedule},400)
    sql(f"UPDATE servers SET agent_version='0.10.1' WHERE id={sid}")
    passed('invalid/overlapping schedules and incompatible agents rejected without changing nodes')
    grant=a.call('/admin/grants','POST',dict(user_id=uid,plan_id=plan))[0]['id'];url=u.call('/subscription')[0]['url']
    a.call('/agent/config',headers=headers)
    outs=[o for o in getsub(url,'xray')['outbounds'] if o['protocol']!='freedom'];assert len(outs)==2
    config.update(controller=os.environ['ASTRIVA_TEST_AGENT_ORIGIN'],core_path=os.environ['ASTRIVA_TEST_CORE'],xray_path=core,data_dir=str(root/'agent-data'),stats_port=19091)
    file=root/'agent.json';file.write_text(json.dumps(config));file.chmod(0o600)
    lf=(root/'agent.log').open('w');ap=subprocess.Popen([agent,'--config',str(file)],stdout=lf,stderr=lf);processes.append(ap)
    def converged():
        for _ in range(160):
            st=next(x for x in a.call('/admin/servers')[0]['items'] if x['id']==sid)
            if st['running'] and st['applied_revision']==st['desired_revision'] and st['last_seen'] and time.time()-datetime.datetime.fromisoformat(st['last_seen'].replace('Z','+00:00')).timestamp()<8:return
            time.sleep(.25)
        raise AssertionError('agent convergence failed: '+str(st.get('last_error')))
    def pids():return pathlib.Path(f'/proc/{ap.pid}/task/{ap.pid}/children').read_text().strip()
    def exact():
        assert sql(f"SELECT g.upload=COALESCE((SELECT sum(c.upload*c.multiplier_bps/10000) FROM usage_cursors c WHERE c.grant_id=g.id),0) AND g.download=COALESCE((SELECT sum(c.download*c.multiplier_bps/10000) FROM usage_cursors c WHERE c.grant_id=g.id),0) FROM grants g WHERE g.id={grant}")=='t'
    converged();original_pids=pids();assert len(original_pids.split())==2
    echo=http.server.ThreadingHTTPServer(('0.0.0.0',18994),Echo);threading.Thread(target=echo.serve_forever,daemon=True).start()
    for out in outs:probe([out])
    time.sleep(5);exact()
    # Cross a real wall-clock minute. No test clock injection or system-clock changes.
    boundary=(int(time.time())//60+1)*60
    if boundary-time.time()<20:boundary+=60
    tm=lambda t:datetime.datetime.fromtimestamp(t,datetime.timezone(datetime.timedelta(hours=8))).strftime('%H:%M')
    schedule=dict(enabled=True,windows=[dict(start=tm(boundary),end=tm(boundary+600),multiplier_bps=5000)])
    for nid,body in specs.items():
        body['rate_schedule']=schedule;a.call('/admin/nodes/'+str(nid),'PUT',body)
    a.call('/agent/config',headers=headers);converged();assert pids()==original_pids
    desired=a.call('/agent/config',headers=headers)[0];assert all(n['rate_schedule']==schedule for n in desired['nodes'])
    before=sql(f'SELECT upload||\',\'||download FROM grants WHERE id={grant}')
    print('Waiting for real HKT time boundary',tm(boundary),flush=True)
    while time.time()<boundary+4:time.sleep(.5)
    for out in outs:probe([out])
    time.sleep(6);exact();assert pids()==original_pids
    assert sql(f'SELECT count(DISTINCT node_id) FROM usage_cursors WHERE grant_id={grant} AND multiplier_bps=5000 AND download>0')=='2'
    user_nodes=u.call('/subscription')[0]['nodes'];assert all(n['multiplier']==.5 for n in user_nodes)
    assert all(n['current_multiplier_bps']==5000 for n in a.call('/admin/nodes')[0]['items'])
    passed('real HKT boundary charges both cores at 0.5x, preserves core PIDs and displays effective rate')
    for rate in [20000,0]:
        schedule={**schedule,'windows':[{**schedule['windows'][0],'multiplier_bps':rate}]}
        for nid,body in specs.items():body['rate_schedule']=schedule;a.call('/admin/nodes/'+str(nid),'PUT',body)
        a.call('/agent/config',headers=headers);converged();assert pids()==original_pids
        before=sql(f'SELECT upload||\',\'||download FROM grants WHERE id={grant}')
        for out in outs:probe([out])
        time.sleep(6);exact()
        assert sql(f'SELECT count(DISTINCT node_id) FROM usage_cursors WHERE grant_id={grant} AND multiplier_bps={rate} AND download>0')=='2'
        if rate==0:assert before==sql(f'SELECT upload||\',\'||download FROM grants WHERE id={grant}')
    passed('live schedule edits to 2x and free traffic retain counters without restarting either core')
    for nid,body in specs.items():body['rate_schedule']={**schedule,'enabled':False};a.call('/admin/nodes/'+str(nid),'PUT',body)
    a.call('/agent/config',headers=headers);converged();assert pids()==original_pids
    for out in outs:probe([out])
    time.sleep(6);exact();assert all(n['multiplier']==1.5 for n in u.call('/subscription')[0]['nodes'])
    # Replay an acknowledged scheduled stream after schedule removal: must not charge again.
    item=json.loads(sql(f"SELECT row_to_json(x) FROM (SELECT run_id,grant_id,node_id,multiplier_bps,upload,download FROM usage_cursors WHERE grant_id={grant} AND multiplier_bps=5000 LIMIT 1) x"))
    hb=dict(version='0.10.1',core_version='1.14.4-yjunit.5',xray_version='Xray 26.10.29-yjunit.1',revision=desired['revision'],running=True,error='',usage=[item])
    before=sql(f'SELECT upload||\',\'||download FROM grants WHERE id={grant}')
    a.call('/agent/heartbeat','POST',hb,headers=headers);a.call('/agent/heartbeat','POST',hb,headers=headers)
    assert before==sql(f'SELECT upload||\',\'||download FROM grants WHERE id={grant}')
    bad={**item,'run_id':str(uuid.uuid4()),'multiplier_bps':12345};a.call('/agent/heartbeat','POST',{**hb,'usage':[bad]},400,headers)
    passed('disabled schedule restores base rate; duplicate delayed reports dedupe and unissued rates fail authorization')
    # Existing-node protocol changes must be atomic across SQL constraints.
    nid=next(iter(specs));body=specs[nid]
    ss={**body,'protocol':'shadowsocks','protocol_options':{},'ss_method':'2022-blake3-aes-128-gcm','ss_obfs':'none','ss_host':'','cert_mode':'none'}
    a.call('/admin/nodes/'+str(nid),'PUT',ss);a.call('/agent/config',headers=headers);converged()
    row=next(x for x in a.call('/admin/nodes')[0]['items'] if x['id']==nid);assert row['protocol']=='shadowsocks'
    a.call('/admin/nodes/'+str(nid),'PUT',body);a.call('/agent/config',headers=headers);converged();probe([next(x for x in getsub(url,'xray')['outbounds'] if x['tag']==body['name'])])
    passed('existing VLESS -> Shadowsocks -> VLESS protocol selection saves atomically and reconnects')
    echo.shutdown()
finally:
    print('Rate test artifacts:',root,flush=True)
    for p in processes:
        if p.poll() is None:p.terminate();p.wait(timeout=10)
    if process and process.poll() is None:process.terminate();process.wait(timeout=10)
