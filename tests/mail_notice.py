#!/usr/bin/env python3
"""Targeted notice audience/queue checks on an isolated *_test PostgreSQL database.
No real mail or Telegram delivery: fixture queue timestamps are held in the future.
"""
from pathlib import Path
import uuid
fixture=Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(Path(__file__).with_name('api.py')),'exec'))
def preview(scope='all',ids=None,status=200):
 return a.call('/admin/mail-notice/preview','POST',{'scope':scope,'plan_ids':ids or []},status)[0]
def batch(scope='all',ids=None,message='套餐通知测试'):
 audience={'scope':scope,'plan_ids':ids or []}
 return {'message':message,'audience':audience,'idempotency':str(uuid.uuid4()),'fingerprint':preview(scope,ids)['fingerprint']}
def clear_rate():sql("DELETE FROM rate_limits WHERE key LIKE 'notice:%'")
def send(b,status=200):return a.call('/admin/mail-notice','POST',b,status)[0]
def recipients(b):
 return json.loads(sql("SELECT COALESCE(json_agg(recipient ORDER BY recipient),'[]'::json) FROM mail_jobs WHERE dedupe LIKE 'notice-"+b['idempotency']+"-%'"))
def expected(ids):return sorted([email if i==1 else f'notice{i}@example.test' for i in ids])
try:
 start();a=Client();a.login(email,secret)
 # All queuing executes normally; outbound workers cannot claim fixture jobs.
 sql("ALTER TABLE mail_jobs ALTER COLUMN next_at SET DEFAULT now()+interval '1 year'; ALTER TABLE telegram_jobs ALTER COLUMN next_at SET DEFAULT now()+interval '1 year'")
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,enabled,deleted,listed) VALUES(100,'标准套餐',30,10000,true,false,true),(101,'已停用的历史套餐',30,10000,false,false,false),(102,'暂无用户套餐',30,10000,true,false,true),(103,'已删除套餐',30,10000,false,true,false)")
 for i in range(2,13):
  sql(f"INSERT INTO users(id,email,name,password_hash) SELECT {i},'notice{i}@example.test','通知用户{i}',password_hash FROM users WHERE id=1")
 sql("SELECT setval('users_id_seq',12); UPDATE users SET enabled=false WHERE id=9; UPDATE users SET deleted_at=now() WHERE id=10; UPDATE users SET subscription_frozen=true WHERE id=5")
 for uid,pid in [(2,100),(3,100),(4,100),(5,100),(6,101),(8,100),(9,100),(10,100),(11,103),(12,101)]:
  sql(f"INSERT INTO grants(user_id,plan_id,quota_bytes,expires_at) VALUES({uid},{pid},10000,now()+interval '30 days')")
 sql("UPDATE grants SET expires_at=now()-interval '1 day' WHERE user_id=3; UPDATE grants SET upload=quota_bytes WHERE user_id=4; UPDATE grants SET one_time=true,expires_at='9999-12-31T00:00:00Z' WHERE user_id=6; UPDATE grants SET enabled=false WHERE user_id=8")
 sql("UPDATE telegram_settings SET enabled=true,bot_id=123456; INSERT INTO telegram_bindings(user_id,bot_id,telegram_id) SELECT id,123456,id+10000 FROM users")
 viewer=Client();viewer.login('notice2@example.test',secret)
 for c,status in [(Client(),401),(viewer,403)]:
  c.call('/admin/mail-notice/preview','POST',{'scope':'all'},status)
  c.call('/admin/mail-notice','POST',{'message':'x','idempotency':str(uuid.uuid4())},status)
 a.call('/admin/mail-notice/preview','POST',{'scope':'all'},403,{'X-CSRF-Token':'bad'})
 a.call('/admin/mail-notice','POST',{'message':'x','idempotency':str(uuid.uuid4())},403,{'X-CSRF-Token':'bad'})
 for value,status in [({'scope':'invalid'},422),({'scope':'plans','plan_ids':[]},400),({'scope':'all','plan_ids':[100]},400),({'scope':'no_plan','plan_ids':[100]},400),({'scope':'plans','plan_ids':[-1]},400),({'scope':'plans','plan_ids':[999]},400),({'scope':'plans','plan_ids':[103]},400),({'scope':'plans','plan_ids':[100]*501},400),({'scope':'plans','plan_ids':["1); DROP TABLE users;--"]},422)]:
  a.call('/admin/mail-notice/preview','POST',value,status)
 passed('administrator/CSRF boundaries and invalid scope, empty/missing/deleted plans, limits and injection rejection')
 assert preview()['count']==10
 assert preview('plans',[100])['count']==3
 assert preview('plans',[101])['count']==2
 assert preview('plans',[101,100,100])['count']==5
 assert preview('no_plan')['count']==5
 assert preview('plans',[102])['count']==0
 assert sql("SELECT count(*) FROM mail_jobs WHERE dedupe LIKE 'notice-%'")=='0'
 assert [x['id'] for x in a.call('/admin/mail-templates')[0]['notice_plans']]==[100,101,102]
 passed('preview covers active, exhausted, frozen, one-time, expired, revoked, disabled/deleted accounts and disabled/deleted plans without enqueuing')
 b=batch('plans',[101,100,100]);assert send(b)['queued']==5;assert recipients(b)==expected([2,4,5,6,12])
 assert sql("SELECT count(*) FROM telegram_jobs WHERE dedupe LIKE 'mail:notice-"+b['idempotency']+"-%'")=='5'
 assert send({**b,'audience':{'scope':'plans','plan_ids':[100,101]}})['queued']==5
 assert recipients(b)==expected([2,4,5,6,12]);send({**b,'audience':{'scope':'no_plan','plan_ids':[]}},400);send({**b,'message':'不同内容'},400)
 passed('multi-plan sends only selected recipients to email and Telegram; normalized audience participates in idempotency')
 clear_rate();b=batch('no_plan');assert send(b)['queued']==5 and recipients(b)==expected([1,3,7,8,11])
 empty=batch('plans',[102]);send(empty,400);assert not recipients(empty)
 send({'message':'无预览','idempotency':str(uuid.uuid4()),'audience':{'scope':'plans','plan_ids':[100]}},400)
 passed('no-plan sends include expired/revoked users and exclude existing subscribers; empty range and missing filtered preview cannot send')
 clear_rate();b=batch('plans',[100]);sql("UPDATE users SET name='变更后的用户' WHERE id=2");send(b,409)
 assert not recipients(b) and sql("SELECT count(*) FROM mail_notice_batches WHERE id='"+b['idempotency']+"'")=='0'
 b['fingerprint']=preview('plans',[100])['fingerprint'];assert send(b)['queued']==3
 assert recipients(b)==expected([2,4,5])
 passed('same-count recipient information changes reject stale preview atomically; refresh then queues exact recipients')
 clear_rate();b=batch('plans',[100]);clients=[]
 for _ in range(4):
  c=Client();c.login(email,secret);clients.append(c)
 with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
  results=list(pool.map(lambda c:c.call('/admin/mail-notice','POST',b)[0],clients))
 assert all(x['queued']==3 for x in results) and len(recipients(b))==3
 assert sql("SELECT count(*) FROM telegram_jobs WHERE dedupe LIKE 'mail:notice-"+b['idempotency']+"-%'")=='3'
 passed('four concurrent submissions of one batch enqueue each mail and Telegram notification once')
 clear_rate();b=batch('plans',[100]);sql("CREATE FUNCTION fixture_fail_notice() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.recipient='notice4@example.test' THEN RAISE EXCEPTION 'fixture failure'; END IF; RETURN NEW; END $$; CREATE TRIGGER fixture_fail_notice BEFORE INSERT ON mail_jobs FOR EACH ROW EXECUTE FUNCTION fixture_fail_notice()")
 send(b,500);assert not recipients(b)
 assert sql("SELECT count(*) FROM telegram_jobs WHERE dedupe LIKE 'mail:notice-"+b['idempotency']+"-%'")=='0'
 assert sql("SELECT count(*) FROM mail_notice_batches WHERE id='"+b['idempotency']+"'")=='0'
 sql('DROP TRIGGER fixture_fail_notice ON mail_jobs; DROP FUNCTION fixture_fail_notice()');clear_rate();assert send(b)['queued']==3
 passed('mid-batch queue failure rolls back email, Telegram and receipt; retry of the same key succeeds')
 clear_rate();old={'message':'兼容原接口','idempotency':str(uuid.uuid4())};assert send(old)['queued']==10
 for _ in range(2):send(batch('plans',[100]))
 send(batch('plans',[100]),429);assert send(old)['queued']==10
 passed('legacy all-account API remains compatible; hourly send limit remains and completed retries bypass re-send')
 if os.environ.get('ASTRIVA_NOTICE_BROWSER')=='1':
  clear_rate();config=root/'notice-browser.json';config.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'output':str(root)}));config.chmod(0o600)
  subprocess.run(['node',str(Path(__file__).with_name('mail-notice-browser.mjs')),str(config)],check=True)
  assert sql("SELECT count(*) FROM mail_jobs WHERE status='sent'")=='0'
  assert sql("SELECT count(*) FROM telegram_jobs WHERE status='sent'")=='0'
 print('ALL',len(checks),'MAIL NOTICE GROUPS PASSED');print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=15)
 log.close()
