#!/usr/bin/env python3
"""Apply narrowly anchored managed-node hooks to the pinned Xray source."""
from pathlib import Path
import sys
root = Path(sys.argv[1])
source = Path(__file__).parent
for name in ['yjunit_xray.go', 'yjunit_xray_test.go']:
    if (source / name).exists():
        (root / 'app/dispatcher' / name).write_bytes((source / name).read_bytes())
p = root / 'app/dispatcher/default.go'
s = p.read_text()
for signature, result in [
    ('func (d *DefaultDispatcher) Dispatch(ctx context.Context, destination net.Destination) (*transport.Link, error) {', 'return nil, err'),
    ('func (d *DefaultDispatcher) DispatchLink(ctx context.Context, destination net.Destination, outbound *transport.Link) error {', 'return err'),
]:
    assert s.count(signature) == 1
    s = s.replace(signature, signature + '\n if err := yjunitAdmission(ctx); err != nil { ' + result + ' }')
needle = 'func (d *DefaultDispatcher) routedDispatch(ctx context.Context, link *transport.Link, destination net.Destination) {'
assert s.count(needle) == 1
s = s.replace(needle, needle + '\n finish := yjunitObserve(ctx, link); defer finish()')
p.write_text(s)
(root / 'main/commands/all/yjunit_keys.go').write_bytes((source / 'yjunit_xray_keys.go').read_bytes())
p = root / 'main/commands/all/commands.go'
s = p.read_text()
assert s.count('\t\tcmdVLESSEnc,') == 1
p.write_text(s.replace('\t\tcmdVLESSEnc,', '\t\tcmdVLESSEnc,\n        cmdYJunitKeypair,'))
p = root / 'core/core.go'
s = p.read_text()
needle = 'return fmt.Sprintf("%v.%v.%v", Version_x, Version_y, Version_z)'
assert s.count(needle) == 1
p.write_text(s.replace(needle, needle + ' + "-yjunit.1"'))
# Bound unauthenticated VLESS Encryption handshakes too: upstream sets the
# policy deadline only after this extra handshake has already finished.
p = root / 'proxy/vless/inbound/inbound.go'
s = p.read_text()
needle = '\tif h.decryption != nil {\n\t\tvar err error'
assert s.count(needle) == 1
p.write_text(s.replace(needle, '\tif h.decryption != nil {\n        if err := connection.SetReadDeadline(time.Now().Add(h.policyManager.ForLevel(0).Timeouts.Handshake)); err != nil { return err }\n\t\tvar err error'))
