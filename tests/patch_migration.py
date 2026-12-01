#!/usr/bin/env python3
"""Exercise migration 26 against populated legacy tables, entirely rolled back."""
import os,pathlib,urllib.parse,subprocess
config=dict(os.environ)
if config.get('ASTRIVA_TEST_ENV'):
 config.update(dict(l.split('=',1) for l in pathlib.Path(config['ASTRIVA_TEST_ENV']).read_text().splitlines() if l and not l.startswith('#')))
u=urllib.parse.urlsplit(config['DATABASE_URL']);assert u.path.endswith('_test'),'Dedicated test database only'
migration=pathlib.Path(__file__).resolve().parent.parent/'migrations/0026_patch_workflows.sql'
query="""BEGIN;
CREATE SCHEMA patch_migration_fixture;
SET LOCAL search_path=patch_migration_fixture;
CREATE TABLE site_settings(id boolean PRIMARY KEY);
INSERT INTO site_settings VALUES(true);
CREATE TABLE payment_attempts(id uuid PRIMARY KEY);
INSERT INTO payment_attempts VALUES('d90cb6f8-6e15-469d-87d4-aa12a719fb08');
CREATE TABLE tickets(id bigint PRIMARY KEY,status text,updated_at timestamptz);
CREATE TABLE auto_renewals(enabled boolean,status text,last_attempt_at timestamptz,observed_expiry timestamptz,next_attempt_at timestamptz,message text);
INSERT INTO auto_renewals VALUES(true,'insufficient',now()-interval '5 minutes',now()+interval '1 day',now(),'系统每 5 分钟重试');
"""+migration.read_text()+"""
SELECT CASE WHEN (SELECT NOT tos_enabled AND tos_url='' FROM site_settings)
AND (SELECT external_number='d90cb6f86e15469d87d4aa12a719fb08' AND actual_type IS NULL FROM payment_attempts)
AND (SELECT next_attempt_at=last_attempt_at+interval '2 hours' AND message='系统每 2 小时重试' FROM auto_renewals)
THEN 'migration_verified' ELSE 'migration_failed' END;
ROLLBACK;
"""
e={**os.environ,'PGPASSWORD':urllib.parse.unquote(u.password)}
p=subprocess.run(['psql','-X','-At','-v','ON_ERROR_STOP=1','-h',u.hostname,'-p',str(u.port or 5432),'-U',urllib.parse.unquote(u.username),'-d',u.path[1:]],input=query,text=True,capture_output=True,env=e)
assert p.returncode==0 and 'migration_verified' in p.stdout.splitlines(),p.stderr
print('PASS populated legacy payment references and retry schedules migrate correctly; default TOS remains off; fixture rolled back')
