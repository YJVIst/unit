#!/usr/bin/env python3
"""PostgreSQL compatibility is rejected before any backup/update/restore mutation."""
import importlib.util,pathlib,types,unittest.mock as mock
root=pathlib.Path(__file__).resolve().parent.parent
spec=importlib.util.spec_from_file_location('maintenance',root/'deploy/maintenance.py');m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
def check(server,clients,ok):
 queries=[]
 def sql(e,q):
  queries.append(q)
  if q=='SHOW server_version_num':return str(server*10000)
  if q=='SELECT pg_database_size(current_database())':return '1000'
  return 't'
 def run(args):return f'{args[0]} (PostgreSQL) {clients[args[0]]}.6'.encode()
 with mock.patch.object(m,'environment',return_value={}),mock.patch.object(m,'sql',side_effect=sql),mock.patch.object(m,'run',side_effect=run),mock.patch.object(m.shutil,'which',return_value='/safe/tool'),mock.patch.object(m.shutil,'disk_usage',return_value=types.SimpleNamespace(free=2**40)):
  try:m.preflight()
  except m.Failure:assert not ok
  else:assert ok
 assert all(q.startswith(('SHOW ','SELECT ')) for q in queries)
check(18,dict(psql=18,pg_dump=18,pg_restore=18),True)
check(17,dict(psql=18,pg_dump=18,pg_restore=18),True)
check(18,dict(psql=17,pg_dump=17,pg_restore=17),False)
check(18,dict(psql=18,pg_dump=18,pg_restore=17),False)
print('PASS PostgreSQL matching/newer clients accepted; older/mixed clients rejected before mutation')
# Restore must revoke login codes, while pre-feature backups have no such table.
for present in [False,True]:
 queries=[]
 def cleanup_sql(e,q):
  queries.append(q)
  if q.startswith('SELECT to_regclass'):return 't' if present else 'f'
  return ''
 with mock.patch.object(m,'sql',side_effect=cleanup_sql):m.revoke_restored_credentials({})
 assert ('DELETE FROM email_logins;' in queries)==present
 assert ('DELETE FROM password_recoveries;' in queries)==present
 assert any('DELETE FROM sessions' in q for q in queries)
 assert any('DELETE FROM telegram_bind_keys' in q and 'DELETE FROM telegram_unlinks' in q for q in queries)==present
 assert any('UPDATE site_domains SET enabled=false' in q for q in queries)==present
print('PASS restore revokes email login/recovery codes and tolerates legacy backups without either table')
