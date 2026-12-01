#!/usr/bin/env python3
"""DoH IP/ASN policy, real MMDB, exact source identity and atomic updates; isolated DB only."""
from pathlib import Path
from postgres_binary import binary_sql
source=Path(__file__).with_name('doh_monitor.py').read_text()
exec(compile(source[:source.index('\ntry:\n start();')],str(Path(__file__).with_name('doh_monitor.py')),'exec'))
def fw():return a.call('/admin/doh/firewall')[0]
def firewall(expected=200,**changes):
 v=fw();v['config'].update(changes);return a.call('/admin/doh/firewall','PUT',{'config':v['config'],'version':v['version']},expected)[0]
def database():return a.call('/admin/subscription-access/geoip/settings')[0]
def download(expected=200):
 sql("DELETE FROM rate_limits WHERE key LIKE 'geoip-update:%'")
 req=urllib.request.Request(origin+'/api/admin/subscription-access/geoip/download',data=b'{}',headers={'Content-Type':'application/json','Origin':origin,'X-Requested-With':'Astriva','X-CSRF-Token':a.csrf})
 try:r=a.op.open(req,timeout=250)
 except urllib.error.HTTPError as e:r=e
 raw=r.read();assert r.status==expected,(r.status,raw[:200]);return json.loads(raw)
def db_state():return sql("SELECT json_build_object('city',md5(geo_data),'asn',md5(asn_data),'version',version,'city_at',geo_updated_at,'asn_at',asn_updated_at) FROM subscription_access")
try:
 start();a=Client();a.login(email,secret);u=Client();pw='ASN-fixture-password-2026';uid=u.call('/register','POST',{'email':'asn@example.test','name':'asn','password':pw},201)[0]['user']['id'];u.login('asn@example.test',pw)
 v=fw();assert not v['config']['ip_allow'] and not v['config']['asn_allow'] and not v['geo']['asn_ready']
 for path in ['/admin/doh/firewall','/admin/subscription-access/geoip/settings']:
  Client().call(path,status=401);u.call(path,status=403)
 a.call('/admin/doh/firewall','PUT',{'version':v['version'],'config':v['config']},403,{'X-CSRF-Token':'wrong'})
 for field,value in [('ip_allow',['x']),('ip_deny',['::ffff:192.0.2.1/80']),('ip_deny',['1.2.3.4/33']),('asn_allow',['AS0']),('asn_deny',['4294967295']),('asn_allow',["1;DROP TABLE users"]),('asn_allow',['13335']*1001),('ip_allow',['1.1.1.1']*1001)]:firewall(400,**{field:value})
 x=firewall(ip_allow=['::ffff:192.0.2.1/120','192.0.2.0/24'],asn_allow=['as13335','013335']);assert x['config']['ip_allow']==['192.0.2.0/24'] and x['config']['asn_allow']==['AS13335']
 firewall(400,enabled=True);firewall(ip_allow=[],asn_allow=[])
 passed('old config defaults, admin/CSRF gates, invalid IP/ASN/injection/oversized lists, canonicalization and missing-ASN save protection')
 toggle(True);save();fixture_ready()
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit,prices) VALUES(100,'DoH plan',30,1000000,10,'{}'); INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash,agent_version,core_version) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('"+hashlib.sha256(b'a'*64).hexdigest()+"','hex'),'0.10.4','1.14.4-yjunit.5')")
 a.call('/admin/nodes','POST',dict(name='DoH test',server_id=100,address='hk01.nodes.example.test',port=20443,sni='node.example.test',insecure=False,padding=[],cert_mode='self_signed',cert_domain='node.example.test',acme_email='',certificate='',private_key='',enabled=True,plan_ids=[100]));a.call('/admin/grants','POST',{'user_id':uid,'plan_id':100});zid=a.call('/admin/doh/zones','POST',{'name':'nodes.example.test','enabled':True})[0]['id'];a.call('/admin/doh/records','POST',{'zone_id':zid,'name':'hk01.nodes.example.test','record_type':'A','value':'203.0.113.9','ttl':60,'enabled':True})
 t=token(u);time.sleep(2)
 firewall(enabled=True,ip_allow=['203.0.113.0/24','2001:db8::/32'],ip_deny=['203.0.113.7'])
 dns(t,ip='203.0.113.6');dns(t,ip='::ffff:203.0.113.6');dns(t,ip='2001:db8::1');dns(t,ip='203.0.113.7',expected=403);dns(t,ip='203.0.114.1',expected=403)
 firewall(enabled=False);dns(t,ip='203.0.113.7')
 passed('IP/CIDR-only policy requires no geography library, IPv4/IPv6/mapped equivalence, deny priority and disabled bypass')
 real=json.loads(Path(os.environ['ASTRIVA_MAXMIND_CREDENTIALS']).read_text());v=database();a.call('/admin/subscription-access/geoip/settings','PUT',{'provider':'maxmind','version':v['version'],**real})
 fixture_dir=Path(os.environ['ASTRIVA_ASN_FIXTURES']);fixture_dir.mkdir(exist_ok=True)
 if os.environ.get('ASTRIVA_ASN_REUSE')=='1':
  city=(fixture_dir/'city.mmdb').read_bytes();asn=(fixture_dir/'asn.mmdb').read_bytes();binary_sql(env["DATABASE_URL"],"UPDATE subscription_access SET geo_data=$1::bytea,asn_data=$2::bytea,version=version+1",[city,asn])
 else:
  download();v=database();assert v['ready'] and v['asn_ready'] and v['asn_build_epoch']>0 and v['asn_bytes']>0
  before=db_state();sql("CREATE FUNCTION fixture_asn_failure() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'fixture ASN storage failure'; END $$; CREATE TRIGGER fixture_asn_failure BEFORE UPDATE OF asn_data ON subscription_access FOR EACH STATEMENT EXECUTE FUNCTION fixture_asn_failure()")
  download(500);assert db_state()==before
  sql('DROP TRIGGER fixture_asn_failure ON subscription_access;DROP FUNCTION fixture_asn_failure()')
  for col,name in [('geo_data','city.mmdb'),('asn_data','asn.mmdb')]:p=fixture_dir/name;p.write_bytes(bytes.fromhex(sql("SELECT encode("+col+",'hex') FROM subscription_access")));p.chmod(0o600)
  passed('real authenticated City+ASN download, per-library metadata and transaction rollback of both libraries on ASN storage failure')
 firewall(ip_allow=[],ip_deny=[],enabled=False);time.sleep(1.1)
 ips=['1.1.1.1','8.8.8.8','223.5.5.5','2001:4860:4860::8888','2606:4700:4700::1111','::ffff:1.1.1.1','192.0.2.1']
 for ip in ips:dns(t,ip=ip,ua='asn-geography')
 wait_for(lambda:len(a.call('/admin/doh/logs?ua=asn-geography')[0]['items'])==len(ips))
 rows=a.call('/admin/doh/logs?ua=asn-geography')[0]['items'];by={r['client_ip']:r['location'] for r in rows}
 assert by['1.1.1.1']['asn']==13335 and 'CLOUDFLARE' in by['1.1.1.1']['network_organization'].upper()
 assert by['8.8.8.8']['asn']==15169 and by['2001:4860:4860::8888']['asn']==15169
 assert by['2606:4700:4700::1111']['asn']==13335 and by['::ffff:1.1.1.1']==by['1.1.1.1'] and by['192.0.2.1'] is None
 rid=rule('ASN evidence',threshold=1);check();item=alert(rid,uid);e=a.call('/admin/doh/alerts/'+str(item['id'])+'/evidence')[0];assert all(r['location']==by[r['value']] for r in e['items'] if r['value'] in by) and set(by).issubset({r['value'] for r in e['items']})
 passed('actual IPv4/IPv6 ASN numbers and organizations, mapped equality, unknown IP, city coexistence and evidence consistency')
 firewall(enabled=True,ip_allow=['1.1.1.0/24','2606:4700::/32'],asn_allow=['13335'],ua_allow=['mihomo'],empty_ua='allow')
 dns(t,ip='1.1.1.1',ua='');dns(t,ip='::ffff:1.1.1.1',ua='MiHoMo');dns(t,ip='2606:4700:4700::1111',ua='mihomo');dns(t,ip='8.8.8.8',ua='',expected=403);dns(t,ip='1.1.1.1',ua='curl',expected=403)
 firewall(asn_deny=['13335']);dns(t,ip='1.1.1.1',ua='',expected=403)
 firewall(asn_deny=[],ip_deny=['1.1.1.1']);dns(t,ip='1.1.1.1',ua='',expected=403)
 firewall(ip_deny=[],ip_allow=[],asn_allow=['15169'],country_deny=[by['8.8.8.8']['country']]);dns(t,ip='8.8.8.8',ua='',expected=403)
 firewall(country_deny=[],ua_allow=[],asn_allow=['15169']);dns(t,ip='8.8.8.8');dns(t,ip='1.1.1.1',expected=403);dns(t,ip='192.0.2.1',expected=403)
 # A caller's ASN headers never override the local database, GET/POST have identical policy.
 for method in ['GET','POST']:
  target=origin+'/dns-query/'+t
  if method=='GET':target+='?dns='+base64.urlsafe_b64encode(wire()).decode().rstrip('=')
  req=urllib.request.Request(target,method=method,data=wire() if method=='POST' else None,headers={'Content-Type':'application/dns-message','X-Real-IP':'1.1.1.1','CF-ASN':'15169','X-ASN':'15169','User-Agent':'mihomo'})
  try:urllib.request.urlopen(req);raise AssertionError('ASN bypass')
  except urllib.error.HTTPError as ex:assert ex.code==403
 firewall(asn_allow=[],asn_deny=['15169']);dns(t,ip='8.8.8.8',expected=403);dns(t,ip='1.1.1.1');dns(t,ip='192.0.2.1')
 wait_for(lambda:{'ip_deny','ip_allow','asn_allow','asn_deny','country_deny','ua_allow'}.issubset({r['blocked_by'] for r in a.call('/admin/doh/logs?outcome=blocked')[0]['items']}))
 assert {'ip_deny','ip_allow','asn_allow','asn_deny','country_deny','ua_allow'}.issubset({r['blocked_by'] for r in a.call('/admin/doh/logs?outcome=blocked')[0]['items']})
 passed('AND of all allowlists, each denylist wins, empty-UA cannot bypass network rules, unknown ASN handling, spoofed ASN ignored and blocked reasons')
 asn=(fixture_dir/'asn.mmdb').read_bytes();sql('UPDATE subscription_access SET asn_data=NULL,version=version+1');time.sleep(1.1);dns(t,ip='1.1.1.1',expected=503)
 firewall(400,enabled=True);firewall(enabled=False);dns(t,ip='8.8.8.8');firewall(asn_deny=[],enabled=True);dns(t,ip='8.8.8.8')
 binary_sql(env["DATABASE_URL"],"UPDATE subscription_access SET asn_data=$1::bytea,version=version+1",[asn]);time.sleep(1.1)
 # ASN metadata still works without a City database, while country rules require City.
 city=(fixture_dir/'city.mmdb').read_bytes();sql('UPDATE subscription_access SET geo_data=NULL,version=version+1');time.sleep(1.1)
 firewall(asn_allow=['13335']);dns(t,ip='1.1.1.1');dns(t,ip='8.8.8.8',expected=403)
 row=next(r for r in a.call('/admin/doh/logs?ua=asn-geography')[0]['items'] if r['client_ip']=='1.1.1.1');assert row['location']['asn']==13335 and row['country'] is None
 binary_sql(env["DATABASE_URL"],"UPDATE subscription_access SET geo_data=$1::bytea,version=version+1",[city]);time.sleep(1.1)
 firewall(enabled=False,ip_allow=[],ip_deny=[],asn_allow=[],asn_deny=[])
 process.terminate();process.wait(timeout=10);start();assert database()['asn_ready'] and not fw()['config']['enabled']
 passed('missing ASN fails closed, disable/recover works, ASN lookup independent of City availability and restart persistence')
 sql('UPDATE doh_alert_rules SET enabled=false');config=root/'asn-browser.json';config.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'output':str(root),'alert_id':item['id']}));config.chmod(0o600)
 if os.environ.get('ASTRIVA_DOH_BROWSER')=='1':subprocess.run(['node',str(Path(__file__).with_name('asn-firewall-browser.mjs')),str(config)],check=True)
 (root/'asn-results.json').write_text(json.dumps(by,ensure_ascii=False,indent=2))
 print('ALL',len(checks),'ASN FIREWALL GROUPS PASSED');print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 upstream.shutdown();server.shutdown();server.server_close();log.close()
