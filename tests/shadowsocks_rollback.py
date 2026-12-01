#!/usr/bin/env python3
"""Plain SS regression and actual schema-23 -> schema-24 retirement migration.
Uses shadowsocks.py's isolated *_test database and optional real agent/core.
"""
import runpy, pathlib, json, subprocess
n = runpy.run_path(str(pathlib.Path(__file__).with_name('shadowsocks.py')))
sql, start, state = n['sql'], n['start'], n['state']
repo = pathlib.Path(__file__).resolve().parents[1]
# Reconstruct the previously deployed schema inside the isolated test database.
sql((repo/'migrations/0023_shadowsocks_tls.sql').read_text())
sql('DELETE FROM _sqlx_migrations WHERE version=24')
nid = next(iter(n['specs']))
sql(f"UPDATE nodes SET cert_mode='self_signed',sni='tls.example.test',cert_domain='tls.example.test',certificate='retired certificate',private_key='retired key',cert_sha256='retired fingerprint' WHERE id={nid}")
anytls = sql("SELECT jsonb_agg(to_jsonb(n) ORDER BY id)::text FROM nodes n WHERE protocol='anytls'")
keep = "to_jsonb(n)-ARRAY['cert_mode','sni','insecure','padding','cert_domain','acme_email','certificate','private_key','cert_sha256','updated_at']"
before = sql(f'SELECT {keep} FROM nodes n WHERE id={nid}')
try:
    state['log'] = (n['root']/'rollback-server.log').open('w')
    start()
    assert sql('SELECT max(version) FROM _sqlx_migrations WHERE success') == '24'
    assert sql("SELECT count(*) FROM nodes WHERE protocol='shadowsocks' AND cert_mode<>'none'") == '0'
    assert sql(f"SELECT cert_mode='none' AND sni='' AND certificate='' AND private_key='' AND cert_sha256='' FROM nodes WHERE id={nid}") == 't'
    assert before == sql(f'SELECT {keep} FROM nodes n WHERE id={nid}')
    assert anytls == sql("SELECT jsonb_agg(to_jsonb(n) ORDER BY id)::text FROM nodes n WHERE protocol='anytls'")
    # Old browser/API requests cannot re-enable the removed feature.
    a = n['Client'](); a.login(n['original']['email'], n['original']['secret'])
    body = n['specs'][nid] | {'port':24100, 'ss_tls':True}
    a.call('/admin/nodes','POST',body,422)
    try:
        sql(f"UPDATE nodes SET cert_mode='self_signed' WHERE id={nid}")
    except AssertionError:
        pass
    else:
        raise AssertionError('Database accepted retired SS TLS state')
    n['passed']('schema 23 retirement migrates to 24, preserves node identity/password/plan and AnyTLS, rejects SS TLS via API and DB')
    print('Rollback artifacts:', n['root'], flush=True)
finally:
    if state.get('process'):
        state['process'].terminate(); state['process'].wait(timeout=10)
