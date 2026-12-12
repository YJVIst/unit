#!/usr/bin/env python3
"""Isolated PostgreSQL, actual Rust agent/core and protocol interoperability.
Requires the same explicit *_test DSN and trusted local HTTPS as shadowsocks.py.
"""
from enrollment import renew
import datetime,pathlib,os,sys,json,time,socket,subprocess,urllib.request,threading,http.server,hashlib,copy,struct
source=pathlib.Path(__file__).with_name('api.py').read_text().split('\ntry:\n',1)[0]
exec(compile(source,'<isolated-protocol-fixture>','exec'))
core=os.environ['ASTRIVA_TEST_XRAY'];agent=os.environ['ASTRIVA_TEST_AGENT'];destination=os.environ['ASTRIVA_TEST_ECHO_ADDRESS']
client_core=os.environ.get('ASTRIVA_TEST_XRAY_CLIENT',core)
processes=[];results=[]
def getsub(url,fmt='sing-box'):return json.load(urllib.request.urlopen(url+'?format='+fmt))
def probe(outbounds,ok=True,mihomo=False,udp=False,target_host=None):
    name=outbounds[0].get('tag',outbounds[0].get('name'))
    config={'log':{'loglevel':'warning'},'inbounds':[{'protocol':'socks','listen':'127.0.0.1','port':18090,'settings':{'auth':'noauth','udp':True}}],'outbounds':outbounds}
    file=root/'client.json';file.write_text(json.dumps(config));file.chmod(0o600)
    with (root/'clients.log').open('a') as lf:
        lf.write('\nCASE '+str(name)+'\n');lf.flush()
        cmd=[client_core,'run','-c',str(file)] if not mihomo else [os.environ['ASTRIVA_TEST_MIHOMO'],'-f',str(file),'-d',str(root/'mihomo')]
        client=subprocess.Popen(cmd,stdout=lf,stderr=lf)
        try:
            for _ in range(60):
                if client.poll() is not None:raise AssertionError('client exited '+str(name))
                try:c=socket.create_connection(('127.0.0.1',18090),.1);c.close();break
                except OSError:time.sleep(.05)
            cmd=['curl','--noproxy','','--proxy','socks5h://127.0.0.1:18090','--max-time','6','-fsS',f'http://{target_host or destination}:18994/']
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
        if self.path=='/hold':
            self.send_response(200);self.end_headers()
            try:
                for _ in range(150):self.wfile.write(b'tick');self.wfile.flush();time.sleep(.2)
            except OSError:pass
            return
        if self.client_address[0] not in ['127.0.0.1',destination]:self.send_error(403);return
        self.send_response(200);self.send_header('Content-Length','262144');self.end_headers();self.wfile.write(b'D'*262144)
    def do_POST(self):
        size=int(self.headers.get('Content-Length','0'))
        if self.client_address[0] not in ['127.0.0.1',destination] or size>1048576:self.send_error(403);return
        data=self.rfile.read(size);self.send_response(200);self.send_header('Content-Length','64');self.end_headers();self.wfile.write(hashlib.sha256(data).hexdigest().encode())
    def log_message(self,*a):pass
try:
    start();a=Client();a.login(email,secret);u=Client();pw='Xray-test-password-2026'
    uid=u.call('/register','POST',dict(email='xray@example.test',name='Xray Test',password=pw),201)[0]['user']['id'];u.login('xray@example.test',pw)
    plan=a.call('/admin/plans','POST',dict(name='Xray',description='isolated',price_cents=900,duration_days=30,traffic_bytes=1024**3,enabled=True))[0]['id']
    sid=a.call('/admin/servers','POST',dict(name='Xray isolated'))[0]['id']
    config=renew(a,sid);headers={'Authorization':'Bearer '+config['token']}
    sql(f"UPDATE servers SET core_version='1.14.4-yjunit.5',agent_version='0.10.0',xray_version='Xray 26.10.29-yjunit.1' WHERE id={sid}")
    variants=[]
    for p in ['vmess','vless','trojan']:
        for mode in ['packet-up','stream-up','stream-one']:
            variants.append((p,dict(transport='xhttp',xhttp_mode=mode,transport_path='/proxy',transport_host='node.example.test'),'self_signed'))
        for mask in ['none','mkcp-legacy','salamander']:
            variants.append((p,dict(transport='mkcp',kcp_mask=mask,kcp_header='wireguard' if mask=='mkcp-legacy' else '',kcp_secret='test-secret'),'self_signed'))
    for auth in ['x25519','mlkem768']:
        for transport in ['tcp','xhttp','mkcp']:
            variants.append(('vless',dict(transport=transport,vless_auth=auth),'none'))
    variants.append(('vless',dict(transport='xhttp',xhttp_mode='packet-up',xhttp_method='GET',xhttp_data_placement='header',xhttp_padding_obfs=True,xhttp_session_placement='header',xhttp_sequence_placement='query',xhttp_session_table='Base62'),'self_signed'))
    variants += [('vless',dict(transport='xhttp',reality_server='www.cloudflare.com'),'reality'),('trojan',dict(transport='xhttp',reality_server='www.cloudflare.com'),'reality'),('vless',dict(transport='tcp',flow='xtls-rprx-vision',vless_auth='x25519'),'self_signed')]
    specs={}
    for i,(p,options,mode) in enumerate(variants):
        b=dict(protocol=p,protocol_options=options,name=f'{p}-{i}',server_id=sid,address='127.0.0.1',port=25000+i,enabled=True,plan_ids=[plan],multiplier=1.5,cert_mode=mode,cert_domain='node.example.test',sni='node.example.test',insecure=False)
        if mode=='reality':b['sni']='www.cloudflare.com'
        nid=a.call('/admin/nodes','POST',b)[0]['id'];specs[nid]=b
    # A standard protocol must continue through sing-box in the same agent.
    b=dict(protocol='vless',protocol_options={},name='singbox-preserved',server_id=sid,address='127.0.0.1',port=25100,enabled=True,plan_ids=[plan],multiplier=0.75,cert_mode='self_signed',cert_domain='node.example.test',sni='node.example.test',insecure=False)
    sbid=a.call('/admin/nodes','POST',b)[0]['id']
    grant=a.call('/admin/grants','POST',dict(user_id=uid,plan_id=plan))[0]['id'];url=u.call('/subscription')[0]['url']
    original=a.call('/agent/config',headers=headers)[0]
    rows=a.call('/admin/nodes')[0]['items']
    for row in rows:
        assert not row['protocol_options'].get('vless_private') and not row['protocol_options'].get('kcp_secret')
        if row['id'] in specs:a.call('/admin/nodes/'+str(row['id']),'PUT',{**specs[row['id']],'protocol_options':row['protocol_options']})
    refreshed=a.call('/agent/config',headers=headers)[0]
    assert [n['protocol_options'] for n in original['nodes']]==[n['protocol_options'] for n in refreshed['nodes']]
    passed('Xray form options and secret encryption/redaction/preservation')
    profile=getsub(url,'xray')
    direct=next(o['tag'] for o in profile['outbounds'] if o['protocol']=='freedom')
    assert profile['routing']['rules'][-1]['outboundTag']==direct
    outs=[o for o in profile['outbounds'] if o['protocol']!='freedom']
    for n in original['nodes']:
        private=n['protocol_options'].get('vless_private')
        if private:assert private not in json.dumps(profile),'private key leaked into subscription'
    sb=getsub(url,'sing-box');assert len([o for o in sb['outbounds'] if o['type']=='vless'])==1
    for out in outs:
        file=root/'check.json';file.write_text(json.dumps({'outbounds':[out]}))
        p=subprocess.run([client_core,'run','-test','-config',str(file)],capture_output=True)
        assert p.returncode==0,(out['tag'],p.stderr.decode(),p.stdout.decode())
    passed('all Xray native subscriptions validate; incompatible formats exclude extensions')
    config.update(controller=os.environ['ASTRIVA_TEST_AGENT_ORIGIN'],core_path=os.environ['ASTRIVA_TEST_CORE'],xray_path=core,data_dir=str(root/'agent-data'),stats_port=19091)
    file=root/'agent.json';file.write_text(json.dumps(config));file.chmod(0o600)
    lf=(root/'agent.log').open('w');ap=subprocess.Popen([agent,'--config',str(file)],stdout=lf,stderr=lf);processes.append(ap)
    def converged():
        for _ in range(160):
            st=next(x for x in a.call('/admin/servers')[0]['items'] if x['id']==sid)
            if st['running'] and st['applied_revision']==st['desired_revision'] and st['last_seen'] and time.time()-datetime.datetime.fromisoformat(st['last_seen'].replace('Z','+00:00')).timestamp()<8:return
            time.sleep(.25)
        raise AssertionError('agent convergence failed: '+str(st.get('last_error'))+' '+(root/'agent.log').read_text()[-2000:])
    converged()
    idle=socket.create_connection(('127.0.0.1',25018),3);idle.settimeout(15)
    try:assert idle.recv(1)==b'', 'unauthenticated encryption handshake stayed open'
    except ConnectionResetError:pass
    finally:idle.close()
    passed('unauthenticated VLESS Encryption handshake has a bounded deadline')
    echo=http.server.ThreadingHTTPServer(('0.0.0.0',18994),Echo);threading.Thread(target=echo.serve_forever,daemon=True).start()
    udp_socket=socket.socket(socket.AF_INET,socket.SOCK_DGRAM);udp_socket.bind(('0.0.0.0',18995))
    def echo_udp():
        while True:
            try:packet,peer=udp_socket.recvfrom(8192)
            except OSError:return
            if peer[0] in ['127.0.0.1',destination]:udp_socket.sendto(packet,peer)
    threading.Thread(target=echo_udp,daemon=True).start()
    for out in outs:
        try:probe([out],udp=True);results.append(dict(name=out['tag'],ok=True));print('PASS TCP+UDP',out['tag'],flush=True)
        except Exception as e:results.append(dict(name=out['tag'],ok=False,error=str(e)));print('FAIL',out['tag'],str(e),flush=True)
    time.sleep(4)
    exact=sql(f"SELECT g.upload=COALESCE((SELECT sum(c.upload*c.multiplier_bps/10000) FROM usage_cursors c WHERE c.grant_id=g.id),0) AND g.download=COALESCE((SELECT sum(c.download*c.multiplier_bps/10000) FROM usage_cursors c WHERE c.grant_id=g.id),0) FROM grants g WHERE g.id={grant}")
    assert exact=='t','dual-core multiplier ledger mismatch'
    passed('dual-core cumulative counters use exact configured multipliers')
    (root/'xray-results.json').write_text(json.dumps(results,indent=2))
    assert all(r['ok'] for r in results),'protocol interoperability failures'
    # The controller lease, device policy and rules must be identical across cores.
    target=next(x for x in outs if x['tag']=='vless-6')
    target_id=next(n for n,b in specs.items() if b['name']==target['tag'])
    sql(f"DELETE FROM online_devices WHERE user_id={uid}; UPDATE users SET device_limit=1 WHERE id={uid}; INSERT INTO online_devices(server_id,user_id,ip,admitted) VALUES({sid},{uid},'203.0.113.9',true)")
    probe([target],False)
    sql(f"UPDATE users SET device_limit=NULL WHERE id={uid};DELETE FROM online_devices WHERE user_id={uid}")
    # The control and device channels apply policy changes asynchronously.
    deadline=time.monotonic()+8
    while True:
        try:
            probe([target])
            break
        except AssertionError:
            if time.monotonic()>=deadline:raise
            time.sleep(.2)
    passed('device admission denies second device across core boundary and recovers')
    # Hold a stream open: changing a device limit must close an existing session,
    # without relying on a configuration/core restart.
    active=next(x for x in outs if x['tag']=='vless-27')
    cfg={'log':{'loglevel':'warning'},'inbounds':[{'protocol':'socks','listen':'127.0.0.1','port':18090,'settings':{'auth':'noauth'}}],'outbounds':[active]}
    file=root/'active-client.json';file.write_text(json.dumps(cfg));lf=(root/'active-client.log').open('w')
    cp=subprocess.Popen([client_core,'run','-config',str(file)],stdout=lf,stderr=lf);processes.append(cp);time.sleep(.3)
    c=socket.create_connection(('127.0.0.1',18090),3);c.settimeout(10);c.sendall(b'\x05\x01\x00');assert c.recv(2)==b'\x05\x00'
    c.sendall(b'\x05\x01\x00\x01'+socket.inet_aton(destination)+struct.pack('!H',18994));assert c.recv(64)[1]==0
    c.sendall(b'GET /hold HTTP/1.1\r\nHost: echo.test\r\n\r\n');assert b'200' in c.recv(4096)
    before=pathlib.Path(f'/proc/{ap.pid}/task/{ap.pid}/children').read_text().strip()
    sql(f"UPDATE users SET device_limit=1 WHERE id={uid}; INSERT INTO online_devices(server_id,user_id,ip,admitted) VALUES({sid},{uid},'100.64.0.1',true)")
    deadline=time.monotonic()+12;closed=False
    while time.monotonic()<deadline:
        try:
            if not c.recv(4096):closed=True;break
        except ConnectionResetError:closed=True;break
    c.close();cp.terminate();cp.wait(timeout=10)
    assert closed,'device revocation left active Vision connection open'
    assert pathlib.Path(f'/proc/{ap.pid}/task/{ap.pid}/children').read_text().strip()==before,'device policy unnecessarily restarted cores'
    sql(f"UPDATE users SET device_limit=NULL WHERE id={uid};DELETE FROM online_devices WHERE user_id={uid}")
    passed('active Vision session closed on device denial without restarting either core')

    for kind,values in [('port',['18994']),('payload_regex',['GET / HTTP/1'])]:
        a.call('/admin/access-rules/0','PUT',dict(name='Xray audit '+kind,kind=kind,values=values,node_ids=[target_id],enabled=True))
        rule=next(x['id'] for x in a.call('/admin/access-rules')[0]['items'] if x['name']=='Xray audit '+kind)
        a.call('/agent/config',headers=headers);converged();probe([target],False)
        a.call('/admin/access-rules/'+str(rule),'DELETE');a.call('/agent/config',headers=headers);converged();probe([target])
    passed('Xray port and bounded payload audit actually block traffic; removal restores access')
    if os.environ.get('ASTRIVA_XRAY_AUDIT_HOST'):
        host=os.environ['ASTRIVA_XRAY_AUDIT_HOST']
        probe([target],target_host=host)
        for kind,values in [('domain',[host]),('domain_suffix',['astriva.test']),('domain_regex',['^echo[.]audit[.]astriva[.]test$'])]:
            a.call('/admin/access-rules/0','PUT',dict(name='Xray audit '+kind,kind=kind,values=values,node_ids=[target_id],enabled=True))
            rule=next(x['id'] for x in a.call('/admin/access-rules')[0]['items'] if x['name']=='Xray audit '+kind)
            a.call('/agent/config',headers=headers);converged();probe([target],False,target_host=host)
            a.call('/admin/access-rules/'+str(rule),'DELETE');a.call('/agent/config',headers=headers);converged();probe([target],target_host=host)
        passed('Xray exact domain, suffix and domain regex block/recovery')

    def core_pids():return pathlib.Path(f'/proc/{ap.pid}/task/{ap.pid}/children').read_text().strip()
    before=core_pids();sql(f"UPDATE grants SET expires_at=expires_at+interval '1 day' WHERE id={grant}")
    a.call('/agent/config',headers=headers);converged();assert core_pids()==before,'renewal restarted cores'
    passed('metadata-only renewal keeps both core processes and counters')
    sql(f"UPDATE grants SET quota_bytes=upload+download WHERE id={grant}")
    a.call('/agent/config',headers=headers);converged();probe([target],False)
    sql(f"UPDATE grants SET quota_bytes=1073741824 WHERE id={grant}")
    a.call('/agent/config',headers=headers);converged();probe([target])
    passed('quota exhaustion revokes Xray authorization; added quota restores it')
    if os.environ.get('ASTRIVA_XRAY_LEASE_TEST'):
        process.terminate();process.wait(timeout=10)
        time.sleep(67)
        assert not core_pids(),'expired controller lease left a core running'
        start();converged();probe([target])
        passed('loss of controller stops both cores at lease deadline and reconnect recovers')
    a.call('/admin/nodes/'+str(sbid),'PUT',{**b,'enabled':False})
    a.call('/admin/grants/'+str(grant),'DELETE');a.call('/agent/config',headers=headers);converged()
    assert not core_pids(),'zero-authorized Xray-only configuration kept a core running'

    for out in outs[:3]:probe([out],False)
    passed('revoked credentials rejected, zero-user nodes have no listener')
    echo.shutdown();udp_socket.close()
finally:
    print('Xray test artifacts:',root,flush=True)
    for p in processes:
        if p.poll() is None:p.terminate();p.wait(timeout=10)
    if process and process.poll() is None:process.terminate();process.wait(timeout=10)
