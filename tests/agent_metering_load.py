#!/usr/bin/env python3
"""Real agent + synthetic cumulative gRPC counters/WSS controller, no user traffic.
Requires aiohttp/grpcio and trusted ASTRIVA_TEST_SMTP_NAME/CERT/KEY. Records CPU,
RSS, kernel write_bytes, disk-before-delivery, duplicate replay and exact ledger.
This is an accounting load test, NOT a proxy throughput/online-user benchmark.
"""
import asyncio, concurrent.futures, http.server, json, os, pathlib, signal, socket
import ssl, subprocess, sys, tempfile, threading, time, uuid


def varint(v):
    b = bytearray()
    while v > 127:
        b.append((v & 127) | 128); v >>= 7
    b.append(v); return bytes(b)


def field(tag, data):
    return varint(tag << 3 | 2) + varint(len(data)) + data


def core():
    import grpc
    if sys.argv[2] == 'version': print('sing-box version 1.14.4-yjunit.4'); return
    if sys.argv[2] == 'check': return
    path = pathlib.Path(os.environ['ASTRIVA_LOAD_STATE'])
    cfg = json.load(open(sys.argv[-1]))
    names = cfg['experimental']['v2ray_api']['stats']['users']
    def stats(request, context):
        state = json.loads(path.read_text()); value = state['value']
        result = bytearray()
        for name in names:
            for direction, count in [('uplink', value * 101), ('downlink', value * 203)]:
                stat = field(1, f'user>>>{name}>>>traffic>>>{direction}'.encode()) + varint(16) + varint(count)
                result.extend(field(1, stat))
        return bytes(result)
    server = grpc.server(concurrent.futures.ThreadPoolExecutor(max_workers=2))
    server.add_generic_rpc_handlers((grpc.method_handlers_generic_handler('v2ray.core.app.stats.command.StatsService', {'QueryStats': grpc.unary_unary_rpc_method_handler(stats, request_deserializer=lambda v:v, response_serializer=lambda v:v)}),))
    server.add_insecure_port('127.0.0.1:19091'); server.start()
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            raw = json.dumps({'connections':[{'id':str(uuid.uuid4()),'metadata':{'user':name,'sourceIP':'203.0.113.1'}} for name in names]}).encode()
            self.send_response(200); self.send_header('Content-Length',str(len(raw))); self.end_headers(); self.wfile.write(raw)
        def log_message(self, *args): pass
    http.server.ThreadingHTTPServer(('127.0.0.1',19092),Handler).serve_forever()


async def main():
    from aiohttp import web
    os.umask(0o077)
    root = pathlib.Path(tempfile.mkdtemp(prefix='astriva-metering-'))
    count = int(os.environ.get('ASTRIVA_LOAD_USERS','100'))
    seconds = int(os.environ.get('ASTRIVA_LOAD_SECONDS','24'))
    root.joinpath('state.json').write_text(json.dumps({'value':1}))
    fixture = root/'core'; fixture.write_text('#!/bin/sh\nexec '+str(pathlib.Path(sys.executable))+' '+str(pathlib.Path(__file__).resolve())+' --core "$@"\n'); fixture.chmod(0o700)
    data = root/'data'; data.mkdir()
    rate = 12500
    node = dict(id=1,name='fixture',protocol='shadowsocks',port=24998,ss_method='2022-blake3-aes-128-gcm',ss_server_key='AAAAAAAAAAAAAAAAAAAAAA==',ss_obfs='none',ss_host='',multiplier_bps=rate,server_name='',cert_mode='none',cert_domain='',acme_email='',certificate='',private_key='',padding=[],users=[dict(grant_id=i,user_id=i,password=str(uuid.uuid4()),expires_at=int(time.time())+600) for i in range(1,count+1)],rules=[])
    state = {'nodes':[node], 'fail':False, 'drop':False, 'error':[], 'devices':0}
    ledger = {}; seen = {}; channels = {}; batches = []; report_times=[]; duplicates=0
    token = 'b'*64
    def config(): return {'id':0,'event':'config','status':200,'body':{'revision':'load' if state['nodes'] else 'stop','lease_seconds':60,'nodes':state['nodes']}}
    async def handle(request):
        nonlocal duplicates
        assert request.headers['Authorization']=='Bearer '+token
        lane=request.match_info['lane']; ws=web.WebSocketResponse(heartbeat=10); await ws.prepare(request); channels[lane]=ws
        if lane=='control': await ws.send_json(config())
        async for message in ws:
            if message.type!=web.WSMsgType.TEXT: continue
            v=message.json(); op=v['op']; status=200; body={'ok':True}
            if op=='heartbeat':
                batch=v['body']['usage']; assert len(batch)<=2000
                if batch:
                    disk={(u['run_id'],u['grant_id'],u['node_id']):u for u in json.loads((data/'usage.json').read_text())}
                    for u in batch:
                        k=(u['run_id'],u['grant_id'],u['node_id'])
                        if k not in disk or disk[k]['upload']<u['upload'] or disk[k]['download']<u['download']:
                            state['error'].append('report preceded fsync')
                        assert u['multiplier_bps']==rate
                        old=seen.get(k,(0,0)); new=(max(old[0],u['upload']),max(old[1],u['download']))
                        if new==old: duplicates+=1
                        before=(old[0]+old[1])*rate//10000; after=(new[0]+new[1])*rate//10000
                        ledger[k]=ledger.get(k,0)+after-before; seen[k]=new
                    batches.append(len(batch)); report_times.append(time.monotonic())
                if state['drop'] and batch and any(u['upload'] >= state.get('drop_value',0) for u in batch):
                    state['drop']=False; await ws.close(); continue # Commit before connection loss.
                if state['fail']: status=503; body={'ok':False}
            elif op=='devices': state['devices']=max(state['devices'],len(v['body']['devices'])); body={'denied':[]}
            elif op=='admit': body={'allowed':True}
            await ws.send_json({'id':v['id'],'status':status,'body':body})
        return ws
    async def fallback(request):
        if request.method=='GET': return web.json_response(config()['body'])
        return web.json_response({'error':'fallback unavailable'},status=503)
    app=web.Application(); app.router.add_get('/api/agent/channel/{lane}',handle); app.router.add_route('*','/api/agent/{path}',fallback)
    runner=web.AppRunner(app); await runner.setup(); ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);ctx.load_cert_chain(os.environ['ASTRIVA_TEST_SMTP_CERT'],os.environ['ASTRIVA_TEST_SMTP_KEY'])
    site=web.TCPSite(runner,'127.0.0.1',0,ssl_context=ctx); await site.start(); port=site._server.sockets[0].getsockname()[1]
    host=os.environ['ASTRIVA_TEST_SMTP_NAME']; assert socket.gethostbyname(host)=='127.0.0.1'
    cfg=root/'agent.json';cfg.write_text(json.dumps({'controller':f'https://{host}:{port}','token':token,'core_path':str(fixture),'data_dir':str(data),'stats_port':19091}))
    log=(root/'agent.log').open('w'); p=subprocess.Popen([sys.argv[1],'--config',str(cfg)],env={**os.environ,'ASTRIVA_LOAD_STATE':str(root/'state.json'),'NO_PROXY':host,'no_proxy':host},stdout=log,stderr=log)
    measurements={'rss_kib':0,'cpu_seconds':0,'write_bytes':0}; started=time.monotonic()
    def sample():
        stat=pathlib.Path(f'/proc/{p.pid}/stat').read_text().split(); measurements['cpu_seconds']=(int(stat[13])+int(stat[14]))/os.sysconf('SC_CLK_TCK')
        status=pathlib.Path(f'/proc/{p.pid}/status').read_text(); rss=int(next(l for l in status.splitlines() if l.startswith('VmRSS:')).split()[1]);measurements['rss_kib']=max(measurements['rss_kib'],rss)
        io=pathlib.Path(f'/proc/{p.pid}/io').read_text();measurements['write_bytes']=int(next(l for l in io.splitlines() if l.startswith('write_bytes:')).split()[1])
    async def wait(fn, timeout=50):
        until=time.monotonic()+timeout
        while not fn():
            assert p.poll() is None, (root/'agent.log').read_text()[-1500:]
            assert time.monotonic()<until, ('timeout',len(seen),root)
            sample(); await asyncio.sleep(.1)
    async def refresh():
        while True:
            await asyncio.sleep(3)
            ws=channels.get('control')
            if ws and not ws.closed: await ws.send_json(config())
    task=asyncio.create_task(refresh())
    try:
        await wait(lambda:state['devices']==count and len(seen)==count)
        # Freeze each cumulative step for a sample window; disconnect after commit.
        for value in range(2,seconds//3+2):
            state['drop'] = value==3
            tmp=root/'state.next';tmp.write_text(json.dumps({'value':value}));tmp.replace(root/'state.json')
            await asyncio.sleep(3);sample()
        final=value
        if os.environ.get('ASTRIVA_LOAD_FORCE_REPLAY')=='1':
            # Commit one fixed cumulative batch and lose only its acknowledgement.
            await wait(lambda:len(seen)==count and all(v==(final*101,final*203) for v in seen.values()),90)
            final += 1; state['drop']=True; state['drop_value']=final*101
            tmp=root/'state.next';tmp.write_text(json.dumps({'value':final}));tmp.replace(root/'state.json')
            await wait(lambda:not state['drop'],30)
            await wait(lambda:duplicates>0,40)
        await wait(lambda:len(seen)==count and all(v==(final*101,final*203) for v in seen.values()),90)
        state['nodes']=[]
        await channels['control'].send_json(config())
        await asyncio.sleep(4);sample()
        p.terminate();await asyncio.to_thread(p.wait,20)
        # No report can erase accounting; unacknowledged disk records remain replayable.
        for u in json.loads((data/'usage.json').read_text()):
            k=(u['run_id'],u['grant_id'],u['node_id']);old=seen.get(k,(0,0));new=(max(old[0],u['upload']),max(old[1],u['download']))
            ledger[k]=ledger.get(k,0)+(sum(new)*rate//10000-sum(old)*rate//10000);seen[k]=new
        assert not state['error'],state['error']
        assert len(seen)==count and sum(ledger.values())==count*(final*304*rate//10000),(len(seen),sum(ledger.values()))
        result={'synthetic_users':count,'proxy_traffic':False,'seconds':round(time.monotonic()-started,2),'max_batch':max(batches),'batches':len(batches),'duplicate_records':duplicates,'ledger_exact':True,'durability_barrier':True,**measurements,'artifacts':str(root)}
        output=os.environ.get('ASTRIVA_LOAD_REPORT')
        if output:pathlib.Path(output).write_text(json.dumps(result,indent=2)+'\n')
        print(json.dumps(result,ensure_ascii=False),flush=True)
    finally:
        if p.poll() is None:p.terminate();await asyncio.to_thread(p.wait,20)
        task.cancel()
        for ws in channels.values(): await ws.close()
        await runner.cleanup();log.close()

if __name__=='__main__':
    if len(sys.argv)>1 and sys.argv[1]=='--core': core()
    else: asyncio.run(main())
