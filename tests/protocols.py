#!/usr/bin/env python3
"""Isolated PostgreSQL, actual Rust agent/core and protocol interoperability.
Requires the same explicit *_test DSN and trusted local HTTPS as shadowsocks.py.
"""
from enrollment import renew
import pathlib,os,sys,json,time,socket,subprocess,urllib.request,threading,http.server,hashlib,copy,struct
source=pathlib.Path(__file__).with_name('api.py').read_text().split('\ntry:\n',1)[0]
exec(compile(source,'<isolated-protocol-fixture>','exec'))
core=os.environ.get('ASTRIVA_TEST_CLIENT',os.environ['ASTRIVA_TEST_CORE']);agent=os.environ['ASTRIVA_TEST_AGENT'];destination=os.environ['ASTRIVA_TEST_ECHO_ADDRESS']
processes=[];results=[]
def getsub(url,fmt='sing-box'):return json.load(urllib.request.urlopen(url+'?format='+fmt))
def probe(outbounds,ok=True,mihomo=False,udp=False):
    name=outbounds[0].get('tag',outbounds[0].get('name'))
    config=({'log':{'level':'warn'},'dns':{'servers':[{'type':'local','tag':'system'}]},'inbounds':[{'type':'mixed','listen':'127.0.0.1','listen_port':18090}],'outbounds':outbounds,'route':{'final':name,'default_domain_resolver':'system'}} if not mihomo else {'mixed-port':18090,'allow-lan':False,'log-level':'warning','proxies':outbounds,'proxy-groups':[{'name':'TEST','type':'select','proxies':[name]}],'rules':['MATCH,TEST']})
    file=root/'client.json';file.write_text(json.dumps(config));file.chmod(0o600)
    with (root/'clients.log').open('a') as lf:
        lf.write('\nCASE '+str(name)+'\n');lf.flush()
        cmd=[core,'run','-c',str(file)] if not mihomo else [os.environ['ASTRIVA_TEST_MIHOMO'],'-f',str(file),'-d',str(root/'mihomo')]
        client=subprocess.Popen(cmd,stdout=lf,stderr=lf)
        try:
            for _ in range(60):
                if client.poll() is not None:raise AssertionError('client exited '+str(name))
                try:c=socket.create_connection(('127.0.0.1',18090),.1);c.close();break
                except OSError:time.sleep(.05)
            cmd=['curl','--noproxy','','--proxy','http://127.0.0.1:18090','--max-time','6','-fsS',f'http://{destination}:18994/']
            response=subprocess.run(cmd,capture_output=True)
            if not ok:assert response.returncode!=0,'unauthorized request succeeded';return
            assert response.returncode==0 and response.stdout==b'D'*262144,(name,response.stderr.decode())
            body=b'U'*131072;response=subprocess.run(cmd+['--data-binary','@-'],input=body,capture_output=True)
            assert response.returncode==0 and response.stdout.decode()==hashlib.sha256(body).hexdigest(),(name,'upload failed')
            if udp:
                control=socket.create_connection(('127.0.0.1',18090),3);control.sendall(b'\x05\x01\x00');assert control.recv(2)==b'\x05\x00';control.sendall(b'\x05\x03\x00\x01'+b'\0'*6);reply=control.recv(64);assert reply[1]==0
                port=int.from_bytes(reply[-2:],'big');packet=socket.socket(socket.AF_INET,socket.SOCK_DGRAM);packet.settimeout(2)
                try:
                    message=b'Astriva-protocol-UDP-'+os.urandom(24);frame=b'\0\0\0\x01'+socket.inet_aton(destination)+struct.pack('!H',18995)+message
                    for attempt in range(3):
                        packet.sendto(frame,('127.0.0.1',port))
                        try:reply=packet.recv(4096);break
                        except socket.timeout:
                            print('UDP retransmit',name,attempt+1,flush=True)
                            if attempt==2:raise
                    assert reply.endswith(message),(name,'UDP mismatch')
                finally:packet.close();control.close()

        finally:client.terminate();client.wait(timeout=10)
class Echo(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.client_address[0] not in ['127.0.0.1',destination]:self.send_error(403);return
        self.send_response(200);self.send_header('Content-Length','262144');self.end_headers();self.wfile.write(b'D'*262144)
    def do_POST(self):
        size=int(self.headers.get('Content-Length','0'))
        if self.client_address[0] not in ['127.0.0.1',destination] or size>1048576:self.send_error(403);return
        data=self.rfile.read(size);self.send_response(200);self.send_header('Content-Length','64');self.end_headers();self.wfile.write(hashlib.sha256(data).hexdigest().encode())
    def log_message(self,*a):pass
try:
    start();a=Client();a.login(email,secret);u=Client();pw='Protocol-test-password-2026'
    uid=u.call('/register','POST',dict(email='protocol@example.test',name='Protocol Test',password=pw),201)[0]['user']['id'];u.login('protocol@example.test',pw)
    plan=a.call('/admin/plans','POST',dict(name='Protocols',description='isolated',price_cents=900,duration_days=30,traffic_bytes=1024**3,enabled=True))[0]['id']
    sid=a.call('/admin/servers','POST',dict(name='Protocols isolated'))[0]['id']
    config=renew(a,sid);headers={'Authorization':'Bearer '+config['token']}
    sql(f"UPDATE servers SET core_version='1.14.4-yjunit.5',agent_version='0.9.0' WHERE id={sid}")
    variants=[]
    for protocol in ['vmess','vless','trojan','hysteria','hysteria2','tuic','naive','socks','http','mixed','snell','shadowtls']:
        variants.append((protocol,{},'none' if protocol in ['socks','snell','shadowtls'] else 'self_signed'))
    for p in ['vmess','vless','trojan']:
        for t in ['ws','http','grpc','httpupgrade','quic']:
            variants.append((p,dict(transport=t,transport_host='node.example.test',transport_path='/proxy'),'self_signed'))
        variants.append((p,dict(multiplex=True,multiplex_padding=True),'self_signed'))
    variants += [('vless',dict(flow='xtls-rprx-vision'),'self_signed'),('snell',dict(snell_version='5'),'none'),('hysteria2',dict(obfs='salamander',obfs_password='Test-only-obfs-password'),'self_signed')]
    variants += [('vless',dict(flow='xtls-rprx-vision',reality_server='www.cloudflare.com'),'reality'),('trojan',dict(reality_server='www.cloudflare.com'),'reality'),('hysteria2',dict(obfs='gecko',obfs_password='gecko-test-password'),'self_signed'),('naive',dict(udp_over_tcp=True),'self_signed'),('naive',dict(naive_quic=True,udp_over_tcp=True),'self_signed'),('snell',dict(snell_version='5',snell_obfs='http',snell_host='www.example.com'),'none'),('snell',dict(snell_version='5',snell_obfs='tls',snell_host='www.example.com'),'none')]
    variants += [('vmess',dict(alter_id=1,security='aes-128-gcm',global_padding=True,authenticated_length=True),'self_signed'),('socks',dict(udp_over_tcp=True),'none'),('tuic',dict(udp_over_stream=True,congestion_control='bbr'),'self_signed'),('hysteria2',dict(stream_receive_window=1048576,connection_receive_window=4194304,max_concurrent_streams=128,initial_packet_size=1252,disable_path_mtu_discovery=True,idle_timeout=30,keep_alive_period=10),'self_signed')]
    variants += [('hysteria2',dict(up_mbps=0,down_mbps=0,bbr_profile='standard'),'self_signed')]
    if os.environ.get('ASTRIVA_PROTOCOL_FOCUS_H2'):
        variants=[('vless',dict(transport='http',transport_host='node.example.test',transport_path='/proxy',packet_encoding=encoding),'self_signed') for encoding in ['xudp','packetaddr','']]
    specs={}
    for i,(p,options,mode) in enumerate(variants):
        b=dict(protocol=p,protocol_options=options,name=f'{p}-{i}',server_id=sid,address='127.0.0.1',port=25000+i,enabled=True,plan_ids=[plan],multiplier=1.5,cert_mode=mode,cert_domain='node.example.test',sni='node.example.test',insecure=False)
        if mode=='reality':b['sni']='www.cloudflare.com'
        if i==0:
            sql(f"UPDATE servers SET agent_version='0.8.3' WHERE id={sid}")
            assert '更新' in a.call('/admin/nodes','POST',b,400)[0]['error']
            sql(f"UPDATE servers SET agent_version='0.9.0',core_version='1.14.4-yjunit.4' WHERE id={sid}")
            assert '更新' in a.call('/admin/nodes','POST',b,400)[0]['error']
            sql(f"UPDATE servers SET core_version='1.14.4-yjunit.5' WHERE id={sid}")
        nid=a.call('/admin/nodes','POST',b)[0]['id'];specs[nid]=b
    grant=a.call('/admin/grants','POST',dict(user_id=uid,plan_id=plan))[0]['id'];url=u.call('/subscription')[0]['url']
    (root/'protocol-fixture.json').write_text(json.dumps(dict(root=str(root),admin_email=email,admin_password=secret,server_id=sid,plan_id=plan)))
    desired=a.call('/agent/config',headers=headers)[0]
    assert len(desired['nodes'])==len(variants)
    rows=a.call('/admin/nodes')[0]['items'];assert all('private_key' not in x for x in rows)
    for row in rows:
        for key in ['psk','inner_key','obfs_password','reality_private_key']:assert not row['protocol_options'].get(key)
    original={n['id']:n for n in desired['nodes']}
    for row in rows:
        b=specs[row['id']]
        if b['protocol'] in ['snell','shadowtls'] or b['cert_mode']=='reality':
            edited={**b,'protocol_options':row['protocol_options']}
            a.call('/admin/nodes/'+str(row['id']),'PUT',edited)
    refreshed=a.call('/agent/config',headers=headers)[0]
    for node in refreshed['nodes']:assert node['protocol_options']==original[node['id']]['protocol_options'],'editing blank secrets rotated keys'
    passed('all new protocol forms, generated encrypted secrets and authorized agent configuration')
    profile=getsub(url);outs=[x for x in profile['outbounds'] if x['type'] not in ['selector','urltest','direct']]
    for out in outs:
        related=[out]
        if out.get('detour'):related.append(next(x for x in outs if x['tag']==out['detour']))
        file=root/'check.json';file.write_text(json.dumps({'outbounds':related,'route':{'final':out['tag']}}))
        p=subprocess.run([core,'check','-c',str(file)],capture_output=True)
        assert p.returncode==0,(out['tag'],p.stderr.decode())
    passed('emitted sing-box profiles validated by the pinned actual core')
    config.update(controller=os.environ['ASTRIVA_TEST_AGENT_ORIGIN'],core_path=os.environ['ASTRIVA_TEST_CORE'],data_dir=str(root/'agent-data'),stats_port=19091)
    file=root/'agent.json';file.write_text(json.dumps(config));file.chmod(0o600)
    lf=(root/'agent.log').open('w');ap=subprocess.Popen([agent,'--config',str(file)],stdout=lf,stderr=lf);processes.append(ap)
    def converged():
        for _ in range(160):
            st=next(x for x in a.call('/admin/servers')[0]['items'] if x['id']==sid)
            if st['running'] and st['applied_revision']==st['desired_revision']:return
            time.sleep(.25)
        raise AssertionError('agent convergence failed: '+str(st.get('last_error'))+' '+(root/'agent.log').read_text()[-1500:])
    converged()
    echo=http.server.ThreadingHTTPServer(('0.0.0.0',18994),Echo);threading.Thread(target=echo.serve_forever,daemon=True).start()
    udp_socket=socket.socket(socket.AF_INET,socket.SOCK_DGRAM);udp_socket.bind(('0.0.0.0',18995))
    def echo_udp():
        while True:
            try:packet,peer=udp_socket.recvfrom(8192)
            except OSError:return
            if peer[0] in ['127.0.0.1',destination]:udp_socket.sendto(packet,peer)
    threading.Thread(target=echo_udp,daemon=True).start()

    cases=[]
    for out in outs:
        if out['type'] == 'shadowtls':continue
        related=[out]
        if out.get('detour'):related.append(next(x for x in outs if x['tag']==out['detour']))
        cases.append(related)
        try:probe(related,udp=out['type'] in ['vmess','vless','trojan','hysteria','hysteria2','tuic','socks','snell'] or bool(out.get('udp_over_tcp',{}).get('enabled')));results.append(dict(name=out['tag'],client='sing-box',ok=True));print('PASS TCP',out['tag'],flush=True)
        except Exception as e:results.append(dict(name=out['tag'],client='sing-box',ok=False,error=str(e)));print('FAIL TCP',out['tag'],str(e),flush=True)
    clash=getsub(url,'clashmeta')
    for proxy in clash['proxies']:
        try:probe([proxy],mihomo=True,udp=proxy['type'] in ['vmess','vless','trojan','hysteria','hysteria2','tuic','socks5']);results.append(dict(name=proxy['name'],client='mihomo',ok=True));print('PASS MIHOMO',proxy['name'],flush=True)
        except Exception as e:results.append(dict(name=proxy['name'],client='mihomo',ok=False,error=str(e)));print('FAIL MIHOMO',proxy['name'],str(e),flush=True)
    time.sleep(4)
    measured=json.loads(sql(f"SELECT coalesce(json_agg(json_build_object('node_id',node_id,'upload',upload,'download',download)),'[]') FROM usage_cursors WHERE server_id={sid} AND grant_id={grant}"))
    (root/'protocol-results.json').write_text(json.dumps(dict(results=results,metering=measured),indent=2))
    exact = sql(f"SELECT g.upload=COALESCE((SELECT sum(c.upload*c.multiplier_bps/10000) FROM usage_cursors c WHERE c.grant_id=g.id),0) AND g.download=COALESCE((SELECT sum(c.download*c.multiplier_bps/10000) FROM usage_cursors c WHERE c.grant_id=g.id),0) FROM grants g WHERE g.id={grant}")
    assert exact=='t','new protocol multiplier ledger mismatch'
    assert len(measured)==len(variants),'some protocol variants were not metered'
    passed('all variants accounted with exact 1.5x cumulative upload/download charges')
    def core_pids():return pathlib.Path(f'/proc/{ap.pid}/task/{ap.pid}/children').read_text().strip()
    old_pids=core_pids();assert old_pids
    old_usernames={x['type']:x['username'] for x in outs if 'username' in x}
    sql(f"UPDATE grants SET expires_at=expires_at+interval '1 day' WHERE id={grant}; UPDATE nodes SET name=name||'-renamed' WHERE server_id={sid}")
    a.call('/agent/config',headers=headers);converged();time.sleep(1)
    assert core_pids()==old_pids,'metadata/renewal restarted core'
    renewed=getsub(url)
    assert all(x['username']==old_usernames[x['type']] for x in renewed['outbounds'] if 'username' in x)
    for case in cases[:12]:probe(case)
    passed('renewal and renaming preserve cached credentials and running core process')
    for case in cases:
        if not any(r['name']==case[0]['tag'] and r['client']=='sing-box' and r['ok'] for r in results):continue
        sql(f"DELETE FROM online_devices WHERE user_id={uid}; UPDATE users SET device_limit=1 WHERE id={uid}")
        probe(case)
        alternate=copy.deepcopy(case)
        for x in alternate:x['inet4_bind_address']='127.0.0.2'
        probe(alternate,False)
        print('PASS DEVICE',case[0]['tag'],flush=True)
        sql(f"UPDATE users SET device_limit=NULL WHERE id={uid}")
    passed('device limit applied across all successfully connected protocol/transport variants')
    a.call('/admin/grants/'+str(grant),'DELETE');a.call('/agent/config',headers=headers);converged()
    for case in cases:probe(case,False)
    passed('cached credentials rejected after grant revocation; no empty-user open proxy listeners')
    echo.shutdown();udp_socket.close()
    print('Protocol test artifacts:',root,flush=True)
    assert all(r['ok'] for r in results),'Protocol interoperability failures recorded'
finally:
    print('Protocol test artifacts:',root,flush=True)
    for p in processes:
        if p.poll() is None:p.terminate();p.wait(timeout=10)
    if process and process.poll() is None:process.terminate();process.wait(timeout=10)
