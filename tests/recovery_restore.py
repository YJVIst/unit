#!/usr/bin/env python3
"""Run the production post-restore credential revocation against an isolated test DB."""
import pathlib,os,importlib.util,urllib.parse
root=pathlib.Path(__file__).resolve().parent.parent
spec=importlib.util.spec_from_file_location('maintenance',root/'deploy/maintenance.py');m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
e=dict(line.split('=',1) for line in pathlib.Path(os.environ['ASTRIVA_TEST_ENV']).read_text().splitlines() if line and not line.startswith('#'))
assert urllib.parse.urlsplit(e['DATABASE_URL']).path.endswith('_test')
m.sql(e,"INSERT INTO password_recoveries(user_id,email,password_hash,code_hash,encrypted_code) SELECT id,email,password_hash,decode(repeat('aa',32),'hex'),'fixture' FROM users WHERE enabled LIMIT 1 ON CONFLICT(user_id) DO UPDATE SET encrypted_code='fixture'")
assert int(m.sql(e,'SELECT count(*) FROM password_recoveries'))>0
m.sql(e,"INSERT INTO server_retirements(id,server_id,token_hash,state) SELECT '00000000-0000-4000-8000-000000000002',id,decode(repeat('ab',32),'hex'),'pending' FROM servers LIMIT 1 ON CONFLICT DO NOTHING")
m.revoke_restored_credentials(e)
assert m.sql(e,"SELECT count(*) FROM server_retirements WHERE state IN ('pending','running')")=='0'
assert m.sql(e,'SELECT count(*) FROM password_recoveries')=='0'
assert m.sql(e,'SELECT count(*) FROM sessions')=='0'
assert m.sql(e,"SELECT count(*) FROM mail_jobs WHERE status IN ('pending','sending')")=='0'
m.sql(e,'ALTER TABLE password_recoveries RENAME TO password_recoveries_fixture_hidden')
try:m.revoke_restored_credentials(e)
finally:m.sql(e,'ALTER TABLE password_recoveries_fixture_hidden RENAME TO password_recoveries')
print('PASS actual PostgreSQL post-restore recovery/session invalidation and backward compatibility with absent recovery table')
