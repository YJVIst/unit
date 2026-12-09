#!/usr/bin/env python3
"""Ticket image storage and access over real HTTP. The shared fixture requires a *_test database."""
import base64
import pathlib
import os
import struct
import urllib.error
import zlib

fixture = pathlib.Path(__file__).with_name('api.py')
exec(compile(fixture.read_text().split('\ntry:\n', 1)[0], str(fixture), 'exec'))


def png(width=1, height=1, pixels=b'\0\xff\0\0', metadata=b''):
    def chunk(kind, data):
        return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data))
    header = struct.pack('>IIBBBBB', width, height, 8, 2, 0, 0, 0)
    return (b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', header) +
            (chunk(b'tEXt', b'Comment\0' + metadata) if metadata else b'') +
            chunk(b'IDAT', zlib.compress(pixels)) + chunk(b'IEND', b''))


def encode(data):
    return base64.b64encode(data).decode('ascii')


def user_account(name, role='user'):
    client = Client()
    address = name + '@example.test'
    pw = 'Ticket-image-fixture-2026'
    uid = client.call('/register', 'POST', dict(email=address, name=name, password=pw), 201)[0]['user']['id']
    if role == 'support':
        sql(f"UPDATE users SET role='support' WHERE id={uid}")
    client.login(address, pw)
    return client, uid


def download(client, ticket, message):
    url = f'{origin}/api/tickets/{ticket}/images/{message}'
    try:
        return client.op.open(url, timeout=10)
    except urllib.error.HTTPError as err:
        return err


try:
    start()
    admin = Client()
    admin.login(email, secret)
    owner, uid = user_account('photo-owner')
    stranger, _ = user_account('photo-other')
    staff, staff_id = user_account('photo-support', 'support')
    tag = b'PRIVATE-FIXTURE-CAMERA-METADATA'
    payload = encode(png(metadata=tag))
    tid = owner.call('/tickets/0', 'POST', dict(subject='图片工单', body='', image=payload))[0]['id']
    path = f'/tickets/{tid}'
    msg = owner.call(path)[0]['messages'][0]
    assert msg['has_image'] is True and payload not in str(msg)
    mid = msg['id']
    for viewer in [owner, admin, staff]:
        with download(viewer, tid, mid) as resp:
            data = resp.read()
            assert resp.status == 200 and resp.headers['Content-Type'].startswith('image/')
            assert tag not in data and data and 'no-store' in resp.headers['Cache-Control']
            assert resp.headers['X-Content-Type-Options'] == 'nosniff'
    assert download(Client(), tid, mid).status == 401
    assert download(stranger, tid, mid).status in (403, 404)
    other_tid = stranger.call('/tickets/0', 'POST', dict(subject='other', body='hi'))[0]['id']
    assert download(stranger, other_tid, mid).status in (403, 404)
    passed('image-only ticket and metadata removal; owner/staff/admin access, anonymous, unrelated account and mismatched ticket denial')
    staff.call('/support'+path, 'POST', dict(body='收到 👍🏽', image=payload))
    assert owner.call(path)[0]['ticket']['status'] == 'answered'
    owner.call(path, 'POST', dict(body='', image=payload))
    assert owner.call(path)[0]['ticket']['status'] == 'open'
    admin.call(path, 'POST', dict(body='谢谢 ❤️'))
    detail = owner.call(path)[0]
    assert [m['has_image'] for m in detail['messages']] == [True, True, True, False]
    assert detail['messages'][1]['body'] == '收到 👍🏽'
    count = len(detail['messages'])
    invalid = (encode(b'<svg/>'), '%%%invalid%%%', encode(png()[:38]), encode(png(width=100000)))
    for image in invalid:
        owner.call(path, 'POST', dict(body='invalid', image=image), 400)
    assert len(owner.call(path)[0]['messages']) == count
    # A valid screenshot larger than the application's old 512 KiB request limit.
    w, h = 720, 300
    screenshot = png(w, h, b''.join(b'\0' + os.urandom(3*w) for _ in range(h)))
    assert 512 * 1024 < len(screenshot) < 2 * 1024 * 1024
    owner.call(path, 'POST', dict(body='截图', image=encode(screenshot)))
    # An image-only staff reply points back to the protected thread. The notification carries no media.
    smtp = json.dumps(dict(smtp_host='127.0.0.1', smtp_port=1, smtp_from='notify@example.test'))
    sql(f"UPDATE security_settings SET config=config||'{smtp}'::jsonb")
    staff.call('/support'+path, 'POST', dict(body='', image=payload))
    notification = sql("SELECT body||html_body FROM mail_jobs WHERE dedupe LIKE 'ticket-reply-%' ORDER BY id DESC LIMIT 1")
    assert '[图片]' in notification and payload not in notification and '/images/' not in notification
    sql("UPDATE security_settings SET config=config-'smtp_host'-'smtp_port'-'smtp_from'")
    passed('image-only email contains the thread notice without the attachment or a download link')
    for _ in range(15):
        staff.call('/support'+path, 'POST', dict(body='', image=payload))
    count = len(owner.call(path)[0]['messages'])
    staff.call('/support'+path, 'POST', dict(body='over limit', image=payload), 400)
    assert len(owner.call(path)[0]['messages']) == count
    # The rejection rolls back the complete message; plain replies still work at the limit.
    staff.call('/support'+path, 'POST', dict(body='已收到全部截图'))
    passed('per-ticket image limit is enforced atomically; text replies remain available')
    sql(f"INSERT INTO withdrawals(user_id,ticket_id,amount_cents,method,destination,chain,idempotency) VALUES({uid},{tid},100,'alipay','fixture','',gen_random_uuid())")
    assert download(staff, tid, mid).status in (403, 404)
    assert download(admin, tid, mid).status == 200
    admin.call(path, 'POST', dict(body='', close=True))
    owner.call(path, 'POST', dict(body='', image=payload), 400)
    passed('Unicode, image-only replies and timer state, invalid/raster limits, large screenshots, closed tickets and withdrawal restrictions')
finally:
    if process and process.poll() is None:
        process.terminate()
        process.wait(timeout=10)
    log.close()
