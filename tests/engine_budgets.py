#!/usr/bin/env python3
"""Real panel and disposable PostgreSQL. Exercise engine health and metered spending limits."""
from pathlib import Path
from enrollment import renew
import uuid

exec(compile(Path(__file__).with_name('api.py').read_text().split('\ntry:\n',1)[0], '<api fixture>', 'exec'))
GB=1024**3
key=lambda:str(uuid.uuid4())

try:
    start()
    admin, user = Client(), Client()
    admin.login(email,secret)
    password='Budget-test-password-2026'
    address='budget@example.test'
    uid=user.call('/register','POST',dict(email=address,name='Budget',password=password),201)[0]['user']['id']
    user.login(address,password)
    def topup(amount):
        order=user.call('/wallet/topup','POST',dict(amount_cents=amount,idempotency=key()))[0]
        admin.call('/admin/orders/'+str(order['id'])+'/settle','POST',dict(status='paid',reason='Budget test',reference=key(),external_cents=amount))
    def sub():
        return user.call('/subscription')[0]
    def limits(day=0,month=0,alert=0,status=200,previous=None):
        s=previous or sub()
        return user.call('/subscription/metered/limits','POST',dict(daily_cents=day,monthly_cents=month,alert_cents=alert,
            expected_grant=s['grant']['id'],version=s['protection']['version']),status)
    def select(plan,expected=None):
        v=next(p['version'] for p in admin.call('/admin/plans')[0]['items'] if p['id']==plan)
        user.call('/subscription/metered','POST',dict(plan_id=plan,version=v,expected_grant=expected))
    plans=[admin.call('/admin/plans','POST',dict(name='Budget '+str(i),description='',price_cents=0,
        traffic_bytes=1,enabled=True,metered_rate=100,metered_min=50,prices={}))[0]['id'] for i in range(2)]
    topup(500)
    select(plans[0])
    gid=sub()['grant']['id']
    servers=[]; headers=[]; nodes=[]
    def config(i=0):
        return Client().call('/agent/config',headers=headers[i])[0]
    def heartbeat(i,usages,**kwargs):
        body=dict(version='0.13.17',core_version='1.14.4-yjunit.5',xray_version='Xray 26.10.29-yjunit.1',
            revision='',running=False,error='',usage=usages)
        Client().call('/agent/heartbeat','POST',body|kwargs,headers=headers[i])
    def report(i,grant,bytes_,run=None):
        heartbeat(i,[dict(grant_id=grant,node_id=nodes[i],run_id=run or key(),upload=bytes_,download=0,multiplier_bps=10000)])
    for i in range(2):
        sid=admin.call('/admin/servers','POST',dict(name='Budget '+str(i)))[0]['id']
        servers.append(sid)
        headers.append({'Authorization':'Bearer '+renew(admin,sid)['token']})
        heartbeat(i,[])
        base=dict(name='Budget node '+str(i),server_id=sid,address='127.0.0.1',port=22000+i,
            sni='node.example.test',cert_mode='self_signed',cert_domain='node.example.test',insecure=False,enabled=True,plan_ids=plans)
        nodes.append(admin.call('/admin/nodes','POST',base)[0]['id'])
        if i==0:
            xray=admin.call('/admin/nodes','POST',base|dict(name='Xray test',protocol='vless',
                protocol_options=dict(transport='xhttp',xhttp_mode='auto',transport_path='/proxy'),port=22003))[0]['id']
        assert config(i)['nodes'][0]['users'][0]['grant_id']==gid
    d=config()
    states={'sing-box':dict(state='running',restart=0,message=''),'Xray':dict(state='failed',restart=0,message='启动失败')}
    heartbeat(0,[],engines=dict(revision=d['revision'],states=states))
    online={n['id']:n['online'] for n in sub()['nodes']}
    assert online[nodes[0]] and not online[xray],online
    url=f'/admin/servers/{servers[0]}/restart-engine'
    req=dict(engine='Xray',restart=0)
    user.call(url,'POST',req,403)
    admin.call(url,'POST',dict(engine='other',restart=0),400)
    admin.call(url,'POST',req)
    admin.call(url,'POST',req,400)
    after=config()
    assert after['revision']!=d['revision'] and after['engine_restarts']=={'Xray':1}
    heartbeat(0,[],revision=after['revision'],running=True)
    assert next(n for n in sub()['nodes'] if n['id']==xray)['online']
    passed('partial service, stale restart fencing, admin authorization, legacy heartbeat fallback')

    before=sub()
    limits(-1,status=400)
    limits(100000000001,status=400)
    limits(60,80,490)
    limits(10,10,status=400,previous=before)
    report(0,gid,GB//4)
    p=sub()['protection']
    assert (p['today_cents'],p['month_cents'],p['total_cents'],p['pending_cents'],p['balance_cents'])==(25,25,25,25,475),p
    assert p['estimate_days']==19 and int(sql(f"SELECT balance_cents FROM users WHERE id={uid}"))==500
    # Reporting concurrently from multiple servers must not bypass the account limit.
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        list(pool.map(lambda i:report(i,gid,GB),[0,1]))
    paused=sub()
    assert paused['balance_cents']==440 and paused['grant']['metered_limit']=='daily' and not paused['nodes']
    assert all(not n['users'] for i in range(2) for n in config(i)['nodes'])
    assert not Client().call('/agent/device-admit','POST',dict(grant_id=gid,node_id=nodes[0],ip='192.0.2.24'),headers=headers[0])[0]['allowed']
    topup(300)
    assert sub()['grant']['metered_limit']=='daily'
    select(plans[1],gid)
    assert sub()['grant']['metered_limit']=='daily'
    limits(100,80,750)
    second=sub()['grant']['id']
    assert second!=gid and config()['nodes'][0]['users'][0]['grant_id']==second
    report(0,gid,2*GB)
    assert sub()['balance_cents']==740
    report(0,second,GB)
    assert sub()['grant']['metered_limit']=='monthly' and sub()['balance_cents']==720
    passed('pending amounts, competing heartbeats, caps under one yuan, top-up, switching plans and old grant IDs')

    # Simulate midnight by moving posted costs within an isolated database.
    def shift(day):
        sql(f"UPDATE balance_ledger SET metered_day={day} WHERE user_id={uid} AND kind='metered_usage'")
        sql(f"UPDATE grants SET metered_resume_on=metered_today() WHERE user_id={uid} AND enabled")
    def tick():
        process.terminate();process.wait(timeout=10)
        start()
        time.sleep(.4)
    shift("(date_trunc('month',metered_today())-interval '1 day')::date")
    tick()
    s=sub()
    assert not s['grant']['metered_paused'] and s['protection']['month_cents']==0 and s['protection']['total_cents']==80
    assert sql(f"SELECT count(*) FROM mail_jobs WHERE dedupe LIKE 'metered-low-{uid}-%'")=='1'
    limits(30,0,750)
    third=sub()['grant']['id']
    config()
    report(0,third,GB)
    assert sub()['grant']['metered_limit']=='daily' and sub()['balance_cents']==690
    shift("metered_today()-1")
    tick()
    assert not sub()['grant']['metered_paused'] and sub()['protection']['today_cents']==0
    assert sql(f"SELECT count(*) FROM mail_jobs WHERE dedupe LIKE 'metered-low-{uid}-%'")=='1'
    shift("metered_today()-2")
    fourth=sub()['grant']['id']
    config()
    report(0,fourth,GB//4)
    sql(f"UPDATE grants SET metered_last_usage=now()-interval '1 day' WHERE id={fourth}")
    report(0,fourth,GB//4)
    p=sub()['protection']
    assert p['today_cents']==25 and p['pending_cents']==25 and p['total_cents']==160,p
    limits(10)
    assert sub()['grant']['metered_limit']=='daily' and sub()['balance_cents']==640
    limits()
    assert not sub()['grant']['metered_paused'] and sub()['balance_cents']==640
    passed('daily and monthly rollovers, once-daily alert, pending tail across midnight, lowering and removing a limit')
finally:
    if process and process.poll() is None: process.terminate();process.wait(timeout=10)
    log.close()
