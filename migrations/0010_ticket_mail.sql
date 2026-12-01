ALTER TABLE tickets ADD COLUMN priority SMALLINT NOT NULL DEFAULT 1 CHECK(priority BETWEEN 0 AND 2);
CREATE INDEX tickets_priority_idx ON tickets(priority DESC,updated_at DESC,id DESC);
CREATE INDEX tickets_owner_idx ON tickets(user_id,updated_at DESC,id DESC);
CREATE INDEX ticket_messages_thread_idx ON ticket_messages(ticket_id,id);
ALTER TABLE mail_jobs ADD COLUMN html_body TEXT NOT NULL DEFAULT '';
-- Refresh copy while retaining each administrator's notification enable/disable choice.
UPDATE mail_templates SET subject=v.subject,body=v.body FROM (VALUES
('verification','{{site}} · 邮箱验证码',E'您好，\n\n您正在进行{{purpose}}，请在 10 分钟内输入以下验证码：\n\n{{code}}\n\n请勿将验证码分享给任何人。如果这不是您本人的操作，请忽略这封邮件。'),
('notice','{{site}} · 站点通知',E'{{name}}，您好：\n\n{{message}}\n\n如需帮助，可登录站点提交工单，我们会尽快为您处理。'),
('expiry','{{site}} · 套餐即将到期',E'{{name}}，您好：\n\n您的套餐「{{plan}}」即将到期。\n到期时间：{{expires}}\n\n如需继续使用，请前往「我的订阅」续费。续费会延长有效期，流量仍按照原有周期重置。'),
('traffic','{{site}} · 本期流量使用提醒',E'{{name}}，您好：\n\n您的套餐「{{plan}}」已使用至少 80% 的本期流量。\n\n您可以在「我的订阅」查看剩余流量及重置日期，如有需要，可购买流量重置。'),
('login','{{site}} · 账户登录提醒',E'{{name}}，您好：\n\n您的账户刚刚完成了一次登录。\n登录时间：{{time}}\n来源 IP：{{ip}}\n\n如果这不是您本人的操作，请立即修改密码，并在账户安全中撤销其他登录会话。')
) AS v(kind,subject,body) WHERE mail_templates.kind=v.kind;
INSERT INTO mail_templates(kind,subject,body) VALUES('ticket_reply','{{site}} · 工单 #{{ticket_id}} 有新回复',E'{{name}}，您好：\n\n您的工单「{{ticket_subject}}」收到了管理员回复：\n\n{{reply}}\n\n请登录站点查看完整对话或继续回复。请勿直接回复这封邮件。');
