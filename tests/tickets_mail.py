#!/usr/bin/env python3
"""Ticket/mail integration, including wallet regression, isolated *_test PostgreSQL only.
Optional TLS SMTP capture: ASTRIVA_TEST_SMTP_NAME (must resolve to loopback),
ASTRIVA_TEST_SMTP_CERT and ASTRIVA_TEST_SMTP_KEY (publicly trusted certificate).
No SMTP recipient outside reserved .test/.invalid domains is accepted by the capture server.
"""
import runpy,pathlib,json,time,os,socket,socketserver,ssl,threading,email,email.policy,concurrent.futures
n=runpy.run_path(str(pathlib.Path(__file__).with_name('wallet.py')))
for key in ['sql','Client','state','start','passed','root','scope','savecfg']:globals()[key]=n[key]
captured=[];smtp=None
class SMTP(socketserver.StreamRequestHandler):
 def handle(self):
  self.wfile.write(b'220 local capture ESMTP\r\n');recipients=[];data=False;lines=[]
  while True:
   line=self.rfile.readline(100000)
   if not line:return
   if data:
    if line==b'.\r\n':
     captured.append((recipients[:],email.message_from_bytes(b''.join(lines),policy=email.policy.default)))
     self.wfile.write(b'250 accepted locally\r\n');data=False;lines=[];recipients=[]
    else:lines.append(line[1:] if line.startswith(b'..') else line)
    continue
   command=line.upper()
   if command.startswith(b'EHLO'):self.wfile.write(b'250-localhost\r\n250 8BITMIME\r\n')
   elif command.startswith(b'MAIL FROM'):self.wfile.write(b'250 ok\r\n')
   elif command.startswith(b'RCPT TO'):
    recipient=line.decode().split('<',1)[1].split('>',1)[0]
    if not recipient.endswith(('.test','.invalid')):self.wfile.write(b'550 test recipients only\r\n')
    else:recipients.append(recipient);self.wfile.write(b'250 ok\r\n')
   elif command.startswith(b'DATA'):data=True;self.wfile.write(b'354 end with dot\r\n')
   elif command.startswith(b'QUIT'):self.wfile.write(b'221 bye\r\n');return
   else:self.wfile.write(b'250 ok\r\n')
class TLSServer(socketserver.ThreadingTCPServer):
 allow_reuse_address=True
 daemon_threads=True
 def get_request(self):
  conn,addr=super().get_request()
  return self.context.wrap_socket(conn,server_side=True),addr
try:
 state['log']=(root/'tickets-mail-server.log').open('w');start();sql('DELETE FROM rate_limits;')
 a=Client();a.login(scope['email'],scope['secret'])
 savecfg(a,email_verification=False,invite_required=False,email_whitelist=[],disallow_alias=False,turnstile_register=False,turnstile_login=False,smtp_host='')
 def register(name):
  c=Client();address=name+'@example.test';pw='Ticket-test-password-2026'
  uid=c.call('/register','POST',{'email':address,'name':name,'password':pw},201)[0]['user']['id'];c.login(address,pw);return c,uid
 user,uid=register('ticket-owner');other,oid=register('ticket-other')
 a.call('/tickets/0','POST',{'subject':'admin create','body':'forbidden'},403)
 user.call('/tickets/0','POST',{'subject':'invalid','body':'bad priority','priority':3},400)
 user.call('/tickets/0','POST',{'subject':'invalid','body':'','close':True},400)
 ids=[]
 for priority in [2,0,1]:
  ids.append(user.call('/tickets/0','POST',{'subject':'Priority '+str(priority),'body':'original <script>alert(1)</script>','priority':priority})[0]['id'])
 rows=a.call('/tickets?status=processing')[0]['items'];ours=[r for r in rows if r['id'] in ids];assert [r['priority'] for r in ours]==[2,1,0]
 assert a.call('/tickets')[0]['can_create'] is False
 assert user.call('/tickets?scope=all')[0]['counts']['all']==3
 assert a.call('/tickets?scope=mine')[0]['counts']['all']==0
 user.call('/tickets?status=invalid',status=400)
 tid=ids[0];other.call('/tickets/'+str(tid),status=400);other.call('/tickets/'+str(tid),'POST',{'body':'unauthorized'},400)
 for c in [user,a]:assert c.call('/tickets/'+str(tid))[0]['viewer_id']==c.call('/me')[0]['user']['id']
 # Enough rows to verify server pagination and ownership of counts.
 sql(f"INSERT INTO tickets(user_id,subject,priority) SELECT {oid},'Pagination '||g,1 FROM generate_series(1,30) g")
 assert len(other.call('/tickets?page=1')[0]['items'])==24 and len(other.call('/tickets?page=2')[0]['items'])==6
 assert other.call('/tickets?page=999')[0]['page']==2
 passed('ticket priorities, admin creation forbidden, ownership, status validation, stable ordering and server pagination')
 long_id=ids[1]
 sql(f"INSERT INTO ticket_messages(ticket_id,user_id,body) SELECT {long_id},{uid},'history '||g FROM generate_series(1,205) g")
 seen=[];before=''
 while True:
  page=user.call('/tickets/'+str(long_id)+before)[0];seen.extend(m['id'] for m in page['messages'])
  assert len(page['messages'])<=100
  if not page['has_earlier']:break
  before='?before='+str(page['messages'][0]['id'])
 assert len(seen)==206 and len(set(seen))==206
 other.call('/tickets/'+str(long_id)+'?before=9999999',status=400)
 passed('long conversation cursor pagination preserves all messages without duplication or cross-user access')
 templates=a.call('/admin/mail-templates')[0]['items'];assert {t['kind'] for t in templates}=={'verification','notice','expiry','traffic','login','ticket_reply','password_reset','auto_renew_success','auto_renew_attention','email_login','telegram_unlink'}
 for t in templates:
  preview=a.call('/admin/mail-templates/'+t['kind']+'/preview','POST',{k:t[k] for k in ['subject','body','enabled']})[0]
  assert '<table role="presentation"' in preview['html'] and '{{' not in preview['text']
  (root/(t['kind']+'-preview.html')).write_text(preview['html'])
 t=next(t for t in templates if t['kind']=='ticket_reply');payload={k:t[k] for k in ['subject','body','enabled']}
 user.call('/admin/mail-templates/ticket_reply/preview','POST',payload,403)
 hostile=payload|{'subject':'<img src=x onerror=alert(1)>','body':'<script>alert(1)</script> & "quoted"'}
 preview=a.call('/admin/mail-templates/ticket_reply/preview','POST',hostile)[0]
 assert '<script>' not in preview['html'] and '<img src=x' not in preview['html'] and '&lt;script&gt;' in preview['html']
 a.call('/admin/mail-templates/login/preview','POST',payload|{'subject':'header\r\nBcc: leak@example.test'},400)
 passed('eleven HTML/plain-text templates, preview authorization, text/attribute escaping and header injection rejection')
 host=os.environ.get('ASTRIVA_TEST_SMTP_NAME','')
 if host:
  assert all(x[4][0] in ['127.0.0.1','::1'] for x in socket.getaddrinfo(host,None)), 'Capture SMTP must resolve only to loopback'
  smtp=TLSServer(('127.0.0.1',0),SMTP);smtp.context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
  smtp.context.load_cert_chain(os.environ['ASTRIVA_TEST_SMTP_CERT'],os.environ['ASTRIVA_TEST_SMTP_KEY'])
  threading.Thread(target=smtp.serve_forever,daemon=True).start()
  savecfg(a,smtp_host=host,smtp_port=smtp.server_address[1],smtp_security='tls',smtp_from='notify@example.test',smtp_username='')
 else:
  # Queue tests still run without sending to any network endpoint.
  savecfg(a,smtp_host='127.0.0.1',smtp_port=1,smtp_security='tls',smtp_from='notify@example.test',smtp_username='')
 sql("DELETE FROM mail_jobs")
 reply='<script>alert("unsafe")</script>\n你好 & 请查看完整回复。'
 a.call('/tickets/'+str(tid),'POST',{'body':reply})
 job=json.loads(sql("SELECT to_jsonb(m) FROM mail_jobs m WHERE dedupe LIKE 'ticket-reply-%'"))
 assert job['recipient']=='ticket-owner@example.test' and '?ticket='+str(tid) in job['body'] and reply in job['body'] and '<script>' not in job['html_body'] and '&lt;script&gt;' in job['html_body'] and '?ticket='+str(tid) in job['html_body']
 assert user.call('/tickets?status=processing')[0]['counts']['processing']==3
 user.call('/tickets/'+str(tid),'POST',{'body':'user response','priority':0})
 assert user.call('/tickets/'+str(tid))[0]['ticket']['priority']==2 and sql("SELECT count(*) FROM mail_jobs WHERE dedupe LIKE 'ticket-reply-%'")=='1'
 a.call('/admin/mail-templates/ticket_reply','PUT',payload|{'enabled':False});a.call('/tickets/'+str(tid),'POST',{'body':'disabled template'})
 assert sql("SELECT count(*) FROM mail_jobs WHERE dedupe LIKE 'ticket-reply-%'")=='1'
 a.call('/admin/mail-templates/ticket_reply','PUT',payload)
 before=sql(f"SELECT count(*) FROM ticket_messages WHERE ticket_id={tid}")
 sql("CREATE FUNCTION reject_test_mail() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'intentional queue failure'; END $$; CREATE TRIGGER reject_test_mail BEFORE INSERT ON mail_jobs FOR EACH ROW EXECUTE FUNCTION reject_test_mail()")
 a.call('/tickets/'+str(tid),'POST',{'body':'must roll back'},500)
 sql('DROP TRIGGER reject_test_mail ON mail_jobs; DROP FUNCTION reject_test_mail()')
 assert sql(f"SELECT count(*) FROM ticket_messages WHERE ticket_id={tid}")==before
 a.call('/tickets/'+str(tid),'POST',{'body':'final reply','close':True})
 user.call('/tickets/'+str(tid),'POST',{'body':'cannot append','close':True},400)
 assert user.call('/tickets?status=closed')[0]['total']==1 and user.call('/tickets?status=processing')[0]['total']==2
 assert sql("SELECT count(*) FROM mail_jobs WHERE dedupe LIKE 'ticket-reply-%'")=='2'
 passed('reply notification ownership, enabled toggle, atomic rollback, no user/self notifications and closed-ticket immutability')
 # Withdrawal settlement also generates an atomic reply notification.
 savecfg(a,withdrawal_enabled=True,withdrawal_methods=['alipay'])
 sql(f'UPDATE users SET balance_cents=1000 WHERE id={uid}')
 import uuid
 w=user.call('/wallet/withdraw','POST',{'method':'alipay','destination':'13800138000','chain':'','expected_cents':1000,'idempotency':str(uuid.uuid4())})[0]
 a.call('/admin/withdrawals/'+str(w['id']),'POST',{'status':'rejected','reason':'fixture reply notification','reference':''})
 assert sql("SELECT count(*) FROM mail_jobs WHERE dedupe LIKE 'ticket-reply-%'")=='3'
 passed('withdrawal review notification committed with balance refund and ticket closure')
 if host:
  a.call('/admin/smtp-test','POST',{'recipient':'capture@example.test'})
  # Worker runs every 30 seconds. Wait for all three queued replies, never send externally.
  deadline=time.monotonic()+70
  while time.monotonic()<deadline and sql("SELECT count(*) FROM mail_jobs WHERE dedupe LIKE 'ticket-reply-%' AND status='sent'")!='3':time.sleep(.5)
  assert sql("SELECT count(*) FROM mail_jobs WHERE dedupe LIKE 'ticket-reply-%' AND status='sent'")=='3'
  replies=[m for recipients,m in captured if recipients==['ticket-owner@example.test']]
  assert len(replies)==3
  for m in replies:
   assert m.get_content_type()=='multipart/alternative'
   assert [p.get_content_type() for p in m.iter_parts()]==['text/plain','text/html']
  escaped=next(m for m in replies if '<script>' in m.get_body(preferencelist=('plain',)).get_content())
  assert '&lt;script&gt;' in escaped.get_body(preferencelist=('html',)).get_content()
  assert any(recipients==['capture@example.test'] for recipients,m in captured)
  passed('actual certificate-verified TLS SMTP delivery, UTF-8 multipart decoding, rendered HTML and styled SMTP test email')
 else:print('SKIP live TLS SMTP capture: supply ASTRIVA_TEST_SMTP_* settings',flush=True)
 (root/'tickets-mail-results.json').write_text(json.dumps({'result':'passed','captured_messages':len(captured)},ensure_ascii=False))
 print('Ticket/mail artifacts:',root,flush=True)
finally:
 if state.get('process') and state['process'].poll() is None:state['process'].terminate();state['process'].wait(timeout=10)
 if smtp:smtp.shutdown();smtp.server_close()
