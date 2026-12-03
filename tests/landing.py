#!/usr/bin/env python3
"""Homepage, auth-route and responsive checks against an isolated *_test database."""
import pathlib,sys,os,json,subprocess
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
try:
 start()
 admin=Client();admin.login(email,secret)
 visitor=Client()
 def catalog():
  value,headers=visitor.call('/public/plans')
  assert headers['Cache-Control']=='no-store'
  return value['items']
 assert catalog()==[]
 visitor.call('/admin/plans',status=401)
 visitor.call('/orders',status=401)
 plan=dict(name='标准套餐',description='首行说明\n第二行说明',duration_days=30,traffic_bytes=1073741824,
           price_cents=99999,device_limit=2,enabled=True,listed=False,
           prices={'monthly':1099,'quarterly':None,'yearly':9900,'one_time':0,'reset':250})
 pid=admin.call('/admin/plans','POST',plan)[0]['id']
 def edit(**changes):
  version=next(v['version'] for v in admin.call('/admin/plans')[0]['items'] if v['id']==pid)
  plan.update(changes)
  admin.call('/admin/plans/'+str(pid),'PUT',dict(plan,version=version))
 assert catalog()==[]
 edit(listed=True)
 item,=catalog()
 assert set(item)=={'id','name','description','traffic_bytes','device_limit','prices','renewals_paused'}
 assert item['description']==plan['description'] and item['prices']=={'monthly':1099,'yearly':9900,'one_time':0,'reset':250}
 edit(prices={**plan['prices'],'monthly':1299})
 assert catalog()[0]['prices']['monthly']==1299
 edit(enabled=False)
 assert catalog()==[]
 edit(enabled=True,listed=False)
 assert catalog()==[]
 edit(listed=True)
 reset_only=dict(plan,name='存量流量包',description='',device_limit=0,prices={'reset':0})
 admin.call('/admin/plans','POST',reset_only)
 removed=admin.call('/admin/plans','POST',dict(plan,name='已删除套餐'))[0]['id']
 admin.call('/admin/plans/'+str(removed),'DELETE')
 assert [v['name'] for v in catalog()]==['标准套餐','存量流量包']
 print('PASS anonymous public plan fields, publication, price edit, delisting, disabling and deletion',flush=True)
 f=root/'landing-fixture.json';f.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'output':str(root)}));f.chmod(0o600)
 subprocess.run(['node',str(pathlib.Path(__file__).with_name('landing-browser.mjs')),str(f)],check=True)
 print('Landing artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
