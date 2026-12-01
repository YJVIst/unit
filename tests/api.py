#!/usr/bin/env python3
"""Real PostgreSQL + HTTP integration. Requires an isolated database ending in _test.
Set ASTRIVA_TEST_ENV to a private env file, or provide DATABASE_URL in the environment.
"""
import os,sys,json,time,pathlib,tempfile,subprocess,urllib.request,urllib.error,urllib.parse,http.cookiejar,concurrent.futures
binary=str(pathlib.Path(sys.argv[1]).resolve());env=os.environ.copy()
if env.get('ASTRIVA_TEST_ENV'):
 env.update(dict(x.split('=',1) for x in pathlib.Path(env['ASTRIVA_TEST_ENV']).read_text().splitlines() if x and not x.startswith('#')))
dsn=urllib.parse.urlsplit(env['DATABASE_URL']);assert dsn.path.endswith('_test'),'Refusing to use a non-test database'
root=pathlib.Path(tempfile.mkdtemp(prefix='astriva-api-'));root.chmod(0o700)
def sql(q):
 e={**env,'PGPASSWORD':urllib.parse.unquote(dsn.password)}
 p=subprocess.run(['psql','-h',dsn.hostname,'-p',str(dsn.port or 5432),'-U',urllib.parse.unquote(dsn.username),'-d',dsn.path[1:],'-At','-v','ON_ERROR_STOP=1'],input=q,text=True,capture_output=True,env=e)
 assert p.returncode==0,p.stderr;return p.stdout.strip()
sql('DROP SCHEMA public CASCADE; CREATE SCHEMA public;')
credentials=root/'admin.txt';email='admin@example.test'
bad_init=subprocess.run([binary,'init-admin','--email',email,'--password-stdin','--credentials',str(credentials)],input=b'short\n',env=env,capture_output=True)
assert bad_init.returncode!=0 and not credentials.exists() and sql("SELECT count(*) FROM users")=='0'
subprocess.run([binary,'init-admin','--email',email,'--site-name','Astriva','--password-stdin','--credentials',str(credentials)],input=b'Installer-test-password-2026\n',env=env,check=True,capture_output=True)
secret=credentials.read_text().split('初始密码：')[1].splitlines()[0]
origin=env.get('ASTRIVA_ORIGIN','http://127.0.0.1:18221');listen=env.get('ASTRIVA_LISTEN','127.0.0.1:18221')
process=None;log=(root/'server.log').open('w')
def start():
 global process
 prefix=['taskset','--cpu-list',env['ASTRIVA_TEST_CPUSET']] if env.get('ASTRIVA_TEST_CPUSET') else []
 if env.get('ASTRIVA_TEST_MEMORY_MIB'):
  # Actual controller-only cgroup limits, leaving the isolated test DB separate.
  unit='astriva-test-'+root.name
  ef=root/'service.env';ef.write_text(''.join(k+'='+json.dumps(v)+'\n' for k,v in env.items() if k.startswith('ASTRIVA_') or k in ('DATABASE_URL','RUST_LOG','PATH')));ef.chmod(0o600)
  subprocess.run(['systemd-run','--quiet','--collect','--unit='+unit,'--property=MemoryMax='+str(int(env['ASTRIVA_TEST_MEMORY_MIB']))+'M','--property=LimitNOFILE=131072','--property=AllowedCPUs='+env.get('ASTRIVA_TEST_CPUSET','0-3'),'--property=EnvironmentFile='+str(ef),binary,'serve','--listen',listen,'--origin',origin],check=True)
  class ServiceProcess:
   pid=int(subprocess.check_output(['systemctl','show',unit,'-p','MainPID','--value']))
   def poll(self):return None if subprocess.run(['systemctl','is-active','--quiet',unit]).returncode==0 else 1
   def terminate(self):
    with open(root/'cgroup.log','w') as f:subprocess.run(['journalctl','-u',unit,'--no-pager','-o','cat'],stdout=f,stderr=subprocess.STDOUT)
    subprocess.run(['systemctl','stop',unit],check=True)
   def wait(self,timeout=10):return 0
  process=ServiceProcess()
  (root/'resource-limits.json').write_text(json.dumps({'systemd':subprocess.check_output(['systemctl','show',unit,'-p','MemoryMax','-p','EffectiveCPUs','-p','LimitNOFILE','-p','LimitNOFILESoft'],text=True),'process_limits':pathlib.Path(f'/proc/{process.pid}/limits').read_text()},indent=2))
 else:
  process=subprocess.Popen(prefix+[binary,'serve','--listen',listen,'--origin',origin],env=env,stdout=log,stderr=log)
 for _ in range(100):
  try:
   with urllib.request.urlopen(origin+'/api/health',timeout=1) as r:assert r.status==200
   return
  except Exception:time.sleep(.1)
 raise AssertionError('Server did not start')
class Client:
 def __init__(self):self.jar=http.cookiejar.CookieJar();self.op=urllib.request.build_opener(urllib.request.HTTPCookieProcessor(self.jar));self.csrf=''
 def call(self,path,method='GET',data=None,status=200,headers=None):
  h={'Content-Type':'application/json','Origin':origin,'X-Requested-With':'Astriva'}
  if self.csrf:h['X-CSRF-Token']=self.csrf
  if headers:h.update(headers)
  req=urllib.request.Request(origin+'/api'+path,method=method,data=None if data is None else json.dumps(({**data, 'password_confirm':data.get('password_confirm',data.get('password',''))} if path=='/register' else data)).encode(),headers=h)
  try:r=self.op.open(req,timeout=15)
  except urllib.error.HTTPError as e:r=e
  raw=r.read();assert r.status==status,(path,r.status,raw[:200]);value=json.loads(raw) if raw and r.headers.get('Content-Type','').startswith('application/json') else {}
  if 'csrf' in value:self.csrf=value['csrf']
  return value,r.headers
 def login(self,email,pw,status=200):return self.call('/login','POST',{'email':email,'password':pw},status)[0]
checks=[]
def passed(s):checks.append(s);print('PASS',s,flush=True)
try:
 start();a=Client();anon=Client();u=Client();other=Client();pw='User-test-password-2026';
 public,_=anon.call('/public');assert public['site_name']=='Astriva'
 anon.call('/admin/stats',status=401);anon.call('/me',status=401)
 a.login(email,secret);assert a.call('/me')[0]['user']['role']=='admin'
 passed('real PostgreSQL migrations, bootstrap administrator and authenticated login')
 before=credentials.read_bytes();p=subprocess.run([binary,'init-admin','--email',email,'--credentials',str(credentials)],env=env,capture_output=True);assert p.returncode!=0 and credentials.read_bytes()==before
 assert credentials.stat().st_mode&0o777==0o600
 passed('bootstrap rerun preserves existing administrator and private credentials')
 anon.call('/register','POST',{'email':'user@example.test','name':'测试用户','password':'short'},400)
 anon.call('/register','POST',{'email':'user@example.test','name':'测试用户','password':pw,'role':'admin'},422)
 anon.call('/register','POST',{'email':'mismatch@example.test','name':'密码不符','password':pw,'password_confirm':'not-the-same'},400)
 data,h=u.call('/register','POST',{'email':' USER@example.test ','name':'测试用户','password':pw},201);uid=data['user']['id'];assert data['user']['role']=='user' and data['user']['email']=='user@example.test'
 assert h.get('set-cookie') is None and 'csrf' not in data and data['login_required'] and h['cache-control']=='no-store'
 u.call('/me',status=401);assert sql(f'SELECT count(*) FROM sessions WHERE user_id={uid}')=='0'
 assert sql(f'SELECT last_login_at IS NULL FROM users WHERE id={uid}')=='t'
 u.login('user@example.test',pw);assert u.call('/me')[0]['user']['id']==uid
 assert 'password_hash' not in json.dumps(data)
 anon.call('/register','POST',{'email':'USER@example.test','name':'重复用户','password':pw},409)
 passed('registration confirmation, no cookie/session or last-login timestamp until explicit login, normalized unique email and fixed user role')
 u.call('/admin/stats',status=403);u.call('/admin/users',status=403);u.call('/admin/settings',status=403)
 u.call('/admin/users','POST',{'email':'evil@example.test','name':'越权用户','password':pw},403)
 u.call('/profile','PATCH',{'name':'其他用户','id':1},422)
 u.call('/profile','PATCH',{'name':'禁止请求'},403,{'X-CSRF-Token':'bad'})
 u.call('/profile','PATCH',{'name':'禁止请求'},403,{'Origin':'https://foreign.example'})
 u.call('/profile','PATCH',{'name':'禁止请求'},403,{'X-Requested-With':'wrong'})
 user,_=u.call('/profile','PATCH',{'name':'正常更新'});assert user['name']=='正常更新'
 passed('server-side administrator isolation, unknown-field rejection, Origin and CSRF enforcement')
 sessions=u.call('/sessions')[0]['items'];assert len(sessions)==1
 second=Client();second.login('user@example.test',pw);assert len(u.call('/sessions')[0]['items'])==2
 admin_sid=a.call('/sessions')[0]['items'][0]['id'];u.call('/sessions/'+admin_sid,'DELETE',status=404)
 a.call(f'/admin/users/{uid}/status','POST',{'enabled':False});u.call('/me',status=401);second.call('/me',status=401)
 other.login('user@example.test',pw,401)
 a.call(f'/admin/users/{uid}/status','POST',{'enabled':True});u.login('user@example.test',pw)
 a.call('/admin/users/1/status','POST',{'enabled':False},400)
 passed('disable revokes every session; re-enable restores login; administrator is protected')
 old=a.call('/admin/settings')[0];new,_=a.call('/admin/settings','PUT',{**old,'registration_open':False,'announcement':'<script>alert(1)</script>'})
 anon.call('/register','POST',{'email':'closed@example.test','name':'注册关闭','password':pw},403)
 a.call('/admin/settings','PUT',old,409)
 a.call('/admin/settings','PUT',{**new,'registration_open':True,'announcement':''})
 passed('registration switch, persistent settings and stale-version conflict detection')
 second.login('user@example.test',pw)
 u.call('/password','POST',{'current':'incorrect-password','password':'New-user-password-2026'},400)
 newpw='New-user-password-2026';u.call('/password','POST',{'current':pw,'password':newpw})
 u.call('/me',status=401);second.call('/me',status=401);other.login('user@example.test',pw,401);u.login('user@example.test',newpw)
 passed('password verification and rotation revoke every prior session')
 count=a.call('/admin/users?q=user%40example.test')[0];assert count['total']==1
 events=a.call('/admin/audit')[0];serialized=json.dumps(events);assert pw not in serialized and secret not in serialized and newpw not in serialized
 assert any(x['action']=='admin.disable_user' for x in events['items'])
 assert sql("SELECT count(*) FROM users WHERE password_hash NOT LIKE '$argon2id$%'")=='0'
 passed('search, audit trail without passwords and Argon2id-only password storage')
 process.terminate();process.wait(timeout=10);start();assert u.call('/me')[0]['user']['id']==uid
 a.call('/admin/stats');passed('PostgreSQL-backed sessions and accounts survive server restart')
 u.call('/sessions/revoke-all','POST',{});u.call('/me',status=401)
 a.call('/logout','POST',{});a.call('/me',status=401)
 passed('single-session logout and revoke-all are enforced by server')
 # Fixed-window limits reset on the minute; keep this assertion within one window.
 if time.time()%60>50:time.sleep(60-time.time()%60+.1)
 sql('DELETE FROM rate_limits;')
 for _ in range(15):other.login('missing@example.test','Incorrect-password-2026',401)
 other.login('missing@example.test','Incorrect-password-2026',429)
 passed('login attempts are rate-limited')
 # Concurrent same-email registrations must result in one account only.
 sql('DELETE FROM rate_limits;')
 def register_once(i):
  c=Client();req=urllib.request.Request(origin+'/api/register',method='POST',data=json.dumps({'email':'race@example.test','name':'并发账户','password':pw,'password_confirm':pw}).encode(),headers={'Content-Type':'application/json','Origin':origin,'X-Requested-With':'Astriva'})
  try:return c.op.open(req,timeout=15).status
  except urllib.error.HTTPError as e:return e.code
 with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:assert sorted(pool.map(register_once,range(2)))==[201,409]
 assert sql("SELECT count(*) FROM users WHERE email='race@example.test'")=='1'
 passed('concurrent registration remains unique under PostgreSQL transactions')
 (root/'result.json').write_text(json.dumps(checks,indent=2));print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
