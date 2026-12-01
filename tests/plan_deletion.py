#!/usr/bin/env python3
"""Plan deletion, ranking and registration regression on an isolated *_test database."""
import runpy, pathlib, uuid, concurrent.futures, json, subprocess, os, urllib.request, urllib.error
n = runpy.run_path(str(pathlib.Path(__file__).with_name('network.py')))
state=n['state']; start=n['start']; sql=n['sql']; Client=n['Client']; root=n['root']; scope=n['scope']; passed=n['passed']; origin=n['origin']
def plan(a, label):
    return a.call('/admin/plans','POST',dict(name=label,description='',price_cents=1000,duration_days=30,traffic_bytes=1073741824,enabled=True,listed=True,prices={'monthly':1000}))[0]['id']
def raw(c,path,method,data=None):
    req=urllib.request.Request(origin+'/api'+path,method=method,data=None if data is None else json.dumps(data).encode(),headers={'Content-Type':'application/json','Origin':origin,'X-Requested-With':'Astriva','X-CSRF-Token':c.csrf})
    try:r=c.op.open(req,timeout=30)
    except urllib.error.HTTPError as e:r=e
    return r.status,json.loads(r.read())
try:
    state['log']=(root/'plan-deletion-server.log').open('w');start();sql('DELETE FROM rate_limits; UPDATE site_settings SET registration_open=true;')
    a=Client();a.login(scope['email'],scope['secret']);u=Client();u.login('user@example.test',scope['newpw']);uid=u.call('/me')[0]['user']['id']
    p=plan(a,'可删除套餐');u.call(f'/admin/plans/{p}','DELETE',status=403)
    no_csrf=Client();no_csrf.login(scope['email'],scope['secret']);no_csrf.csrf='';no_csrf.call(f'/admin/plans/{p}','DELETE',status=403)
    a.call(f'/admin/plans/{p}','DELETE');a.call(f'/admin/plans/{p}','DELETE',status=404)
    assert p not in [v['id'] for v in a.call('/admin/plans')[0]['items']]
    assert sql(f'SELECT count(*) FROM plans WHERE id={p}')=='0'
    a.call(f'/admin/plans/{p}','PUT',dict(name='恢复',description='',price_cents=0,duration_days=30,traffic_bytes=1024,enabled=True),404)
    a.call('/admin/grants','POST',dict(user_id=uid,plan_id=p),400)
    u.call('/orders','POST',dict(plan_id=p,cycle='monthly',idempotency=str(uuid.uuid4())),400)
    passed('plan deletion requires admin + CSRF; deleted plans disappear and cannot be edited, assigned or purchased')
    sid=n['servers'][0]
    p=plan(a,'绑定节点套餐');body=n['node'](sid,p,'删除保护节点',port=25100);body['enabled']=False
    node_id=a.call('/admin/nodes','POST',body)[0]['id']
    response=a.call(f'/admin/plans/{p}','DELETE',status=400)[0];assert '绑定节点' in json.dumps(response,ensure_ascii=False)
    a.call(f'/admin/nodes/{node_id}','DELETE');a.call(f'/admin/plans/{p}','DELETE')
    a.call('/admin/nodes','POST',body,400)
    passed('disabled bound nodes block deletion; removing bindings permits deletion; stale node forms cannot bind deleted plans')
    p=plan(a,'用户保护套餐');gid=a.call('/admin/grants','POST',dict(user_id=uid,plan_id=p))[0]['id']
    sql(f"UPDATE grants SET expires_at=now()-interval '1 day' WHERE id={gid}")
    response=a.call(f'/admin/plans/{p}','DELETE',status=400)[0];assert '仍有用户' in json.dumps(response,ensure_ascii=False)
    a.call(f'/admin/grants/{gid}','DELETE');a.call(f'/admin/plans/{p}','DELETE')
    assert sql(f'SELECT count(*) FROM grants WHERE id={gid}')=='1'
    passed('expired attached users block deletion; revoked historical grants remain intact after deletion')
    p=plan(a,'订单保护套餐');order=u.call('/orders','POST',dict(plan_id=p,cycle='monthly',idempotency=str(uuid.uuid4())))[0]
    response=a.call(f'/admin/plans/{p}','DELETE',status=400)[0];assert '待支付订单' in json.dumps(response,ensure_ascii=False)
    u.call('/orders/'+str(order['id'])+'/cancel','POST',{});a.call(f'/admin/plans/{p}','DELETE')
    assert any(v['id']==order['id'] and v['plan_name']=='订单保护套餐' for v in u.call('/orders')[0]['items'])
    passed('pending orders prevent deletion; cancelled order history is preserved')
    b=Client();b.login(scope['email'],scope['secret'])
    for mode in ['node','grant','order']:
        for i in range(3):
            sql('DELETE FROM rate_limits;')
            p=plan(a,'并发保护 '+mode+str(i))
            path,body=('/admin/nodes',n['node'](sid,p,'并发节点',port=25200+i)) if mode=='node' else (('/admin/grants',dict(user_id=uid,plan_id=p)) if mode=='grant' else ('/orders',dict(plan_id=p,cycle='monthly',idempotency=str(uuid.uuid4()))))
            with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                deletion=pool.submit(raw,a,f'/admin/plans/{p}','DELETE')
                assignment=pool.submit(raw,u if mode=='order' else b,path,'POST',body)
                ds,dr=deletion.result();as_,ar=assignment.result()
            assert (ds,as_) in [(200,400),(400,200)],(mode,ds,dr,as_,ar)
            assert sql(f"SELECT count(*) FROM plans p WHERE p.id={p} AND p.deleted AND (EXISTS(SELECT 1 FROM node_plans WHERE plan_id=p.id) OR EXISTS(SELECT 1 FROM grants WHERE plan_id=p.id AND enabled) OR EXISTS(SELECT 1 FROM orders WHERE plan_id=p.id AND status='pending'))")=='0'
            if as_==200:
                if mode=='node':a.call('/admin/nodes/'+str(ar['id']),'DELETE')
                elif mode=='grant':a.call('/admin/grants/'+str(ar['id']),'DELETE')
                else:u.call('/orders/'+str(ar['id'])+'/cancel','POST',{})
                a.call(f'/admin/plans/{p}','DELETE')
    passed('concurrent plan deletion vs node binding, user assignment and order creation never creates a dangling live reference')
    # Rankings aggregate multiple days/users once per real node and omit removed nodes.
    sql('DELETE FROM daily_usage;')
    active=n['nodes'][:2];removed=node_id
    for day in range(2):
        for node in active+[removed]:
            sql(f"INSERT INTO daily_usage(day,user_id,node_id,upload,download,billed_upload,billed_download) VALUES((now() AT TIME ZONE 'Asia/Hong_Kong')::date-{day},{uid},{node},100,200,100,200)")
    ranked=a.call('/admin/overview?range=7d')[0]['nodes']
    assert len(ranked)==2 and len({v['id'] for v in ranked})==2 and all(v['bytes']==600 for v in ranked),ranked
    assert a.call('/admin/overview?range=today')[0]['nodes'][0]['bytes']==300
    sql('DELETE FROM daily_usage;');assert a.call('/admin/overview?range=today')[0]['nodes']==[]
    passed('node ranking returns two unique current nodes, aggregates days correctly, and leaves an empty ranking empty')
    fixture=root/'registration-fixture.json';fixture.write_text(json.dumps({'origin':origin,'admin':scope['email'],'password':scope['secret'],'output':str(root)}));fixture.chmod(0o600)
    sql('DELETE FROM rate_limits;')
    subprocess.run(['node',str(pathlib.Path(__file__).with_name('registration-browser.mjs')),str(fixture)],env=os.environ,check=True)
    subprocess.run(['node',str(pathlib.Path(__file__).with_name('mobile-turnstile.mjs'))],env={**os.environ,'ASTRIVA_BROWSER_ORIGIN':origin,'ASTRIVA_MOBILE_OUTPUT':str(root/'turnstile')},check=True)
    print('Plan/registration test artifacts:',root)
finally:
    process=state['process']
    if process and process.poll() is None:process.terminate();process.wait(timeout=10)
