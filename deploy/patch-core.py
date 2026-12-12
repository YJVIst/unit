#!/usr/bin/env python3
"""Auditable additions to pinned sing-box: admission before AnyTLS forwarding.
No changes to cryptography or the wire protocol. Included in GPL source archive.
"""
import pathlib,sys
root=pathlib.Path(sys.argv[1]);p=root/'experimental/clashapi/connections.go';s=p.read_text();needle='"sourceIP":        c.Metadata.Source.Addr,';assert needle in s;s=s.replace(needle,needle+'\n            "user": c.Metadata.User,');p.write_text(s)
p=root/'protocol/anytls/inbound.go';s=p.read_text();needle='\th.router.RouteConnectionEx(ctx, conn, metadata, onClose)';assert needle in s;s=s.replace(needle,'''    admitCtx, cancelAdmission := context.WithTimeout(ctx, yjunitAnyTLSAdmissionTimeout)
    admitErr := yjunitAdmit(admitCtx, metadata.User, source.Addr.Unmap().String())
    cancelAdmission()
    if err := admitErr; err != nil {
        if err != errYJunitDenied { h.logger.WarnContext(ctx, err) }
        N.CloseOnHandshakeFailure(conn, onClose, err)
        return
    }
'''+ '\tconn = yjunitFilter(conn, metadata.User)\n' +needle);p.write_text(s)
(root/'protocol/anytls/yjunit_admission.go').write_bytes((pathlib.Path(__file__).parent/'yjunit_admission.go').read_bytes())
(root/'protocol/anytls/yjunit_admission_test.go').write_bytes((pathlib.Path(__file__).parent/'yjunit_admission_test.go').read_bytes())

(root/'protocol/anytls/yjunit_audit.go').write_text((pathlib.Path(__file__).parent/'yjunit_audit.go').read_text())

(root/'protocol/anytls/yjunit_audit_test.go').write_text((pathlib.Path(__file__).parent/'yjunit_audit_test.go').read_text())

# Security-reviewed dependency lock. Refuse a different upstream tree.
import hashlib
expected_mod = "7474d73a63c67cf73253f7d3bd771deecbc096d3fa939bd365480e4d04cb2c21"
assert hashlib.sha256((root/'go.mod').read_bytes()).hexdigest() == expected_mod, 'Unexpected upstream dependency manifest'
for filename in ['go.mod', 'go.sum']:
    (root/filename).write_bytes((pathlib.Path(__file__).parent/('core-'+filename)).read_bytes())

# Multi-user Shadowsocks 2022, TCP HTTP camouflage and the same admission/audit boundary.
p=root/'option/shadowsocks.go';s=p.read_text();s=s.replace('type ShadowsocksInboundOptions struct {','type ShadowsocksInboundOptions struct {\n YJunitObfsHost string `json:"yjunit_obfs_host,omitempty"`');p.write_text(s)
p=root/'protocol/shadowsocks/inbound_multi.go';s=p.read_text();s=s.replace('type MultiInbound struct {','type MultiInbound struct {\n yjunitObfsHost string');s=s.replace('Adapter: inbound.NewAdapter(C.TypeShadowsocks, tag),','Adapter: inbound.NewAdapter(C.TypeShadowsocks, tag),\n yjunitObfsHost: options.YJunitObfsHost,')
s=s.replace('if common.Contains(shadowaead_2022.List, options.Method) {','''if options.Method == "2022-blake3-chacha20-poly1305" {
        if options.Network != "tcp" { return nil, E.New("YJunit ChaCha20 multi-user requires TCP") }
        service = &yjunitChaCha{timeout:int64(udpTimeout.Seconds()),handler:adapter.NewLegacyUpstreamHandler(adapter.InboundContext{}, inbound.newConnection, inbound.newPacketConnection, inbound),clock:ntp.TimeFuncFromContext(ctx)}
    } else if common.Contains(shadowaead_2022.List, options.Method) {''')
needle='\terr := h.service.NewConnection(ctx, conn, adapter.UpstreamMetadata(metadata))';assert needle in s
s=s.replace(needle,'''    conn.SetReadDeadline(time.Now().Add(10*time.Second))
    if h.yjunitObfsHost != "" {
        wrapped, err := yjunitHTTP(conn, h.yjunitObfsHost)
        if err != nil { N.CloseOnHandshakeFailure(conn,onClose,err);return }
        conn = wrapped
    }
    conn = &yjunitReplayConn{Conn:conn,reader:conn,first:true}
'''+needle)
needle='\treturn h.router.RouteConnection(ctx, conn, metadata)';assert needle in s
s=s.replace(needle,'''    if err := yjunitAdmit(ctx,metadata.User,metadata.Source.Addr.Unmap().String()); err != nil {
        if err != errYJunitDenied { h.logger.WarnContext(ctx, err) }; return err
    }
    conn.SetReadDeadline(time.Time{})
    conn=yjunitFilter(conn,metadata.User)
'''+needle)
p.write_text(s)
for name in ['yjunit_admission.go','yjunit_admission_test.go','yjunit_audit.go','yjunit_audit_test.go']:
    (root/'protocol/shadowsocks'/name).write_text((root/'protocol/anytls'/name).read_text().replace('package anytls','package shadowsocks'))
for name in ['yjunit_shadowsocks.go','yjunit_shadowsocks_test.go']:
    p=pathlib.Path(__file__).parent/name
    if p.exists():(root/'protocol/shadowsocks'/name).write_bytes(p.read_bytes())

# New authenticated protocols share the same boundary for TCP and UDP. Keep
# existing AnyTLS/SS paths unchanged and do not charge multiplex carriers twice.
for name in ['yjunit_admission.go','yjunit_admission_test.go','yjunit_audit.go','yjunit_audit_test.go']:
    (root/'route'/name).write_text((pathlib.Path(__file__).parent/name).read_text().replace('package anytls','package route'))
for name in ['yjunit_route.go','yjunit_route_test.go']:
    (root/'route'/name).write_bytes((pathlib.Path(__file__).parent/name).read_bytes())
p=root/'route/route.go';s=p.read_text()
for signature, filtering in [
    ('func (r *Router) routeConnection(ctx context.Context, conn net.Conn, metadata adapter.InboundContext, onClose N.CloseHandlerFunc) error {', '\n        conn = yjunitFilter(conn, metadata.User)'),
    ('func (r *Router) routePacketConnection(ctx context.Context, conn N.PacketConn, metadata adapter.InboundContext, onClose N.CloseHandlerFunc) error {', '\n        conn = yjunitPacketFilter(conn, metadata.User)')]:
    assert s.count(signature)==1
    s=s.replace(signature,signature+'\n    if yjunitManaged(metadata) {\n        if err := yjunitRouteAdmit(ctx, metadata); err != nil { return err }'+filtering+'\n    }')
p.write_text(s)

# SOCKS/HTTP/Naive usernames are stable per account. The accounting identity is
# a separate server-side label, as for VMess/Trojan; tariff/plan changes must not
# invalidate cached client credentials. No changes to protocol authentication.
for filename, structs in [('simple.go',['SocksInboundOptions','HTTPMixedInboundOptions']),('naive.go',['NaiveInboundOptions'])]:
    p=root/'option'/filename;s=p.read_text()
    for struct in structs:
        needle='type '+struct+' struct {';assert s.count(needle)==1
        s=s.replace(needle,needle+'\n YJunitUserNames map[string]string `json:"yjunit_user_names,omitempty"`')
    p.write_text(s)
for protocol in ['socks','http','mixed','naive']:
    p=root/'protocol'/protocol/'inbound.go';s=p.read_text()
    needle='type Inbound struct {';assert s.count(needle)==1
    s=s.replace(needle,needle+'\n yjunitUserNames map[string]string')
    needle='inbound := &Inbound{' if protocol!='naive' else 'inbound := &Inbound{'
    # All four constructors use the inbound local; verify rather than guessing.
    assert needle in s,protocol
    s=s.replace(needle,needle+'\n yjunitUserNames: options.YJunitUserNames,',1)
    receiver='n' if protocol=='naive' else 'h';user='userName' if protocol=='naive' else 'user'
    needle='metadata.User = '+user;assert needle in s
    s=s.replace(needle,needle+'\n if name := '+receiver+'.yjunitUserNames['+user+']; name != "" { metadata.User = name }')
    p.write_text(s)
