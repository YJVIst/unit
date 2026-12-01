-- Login codes are isolated from registration, recovery and email changes.
CREATE TABLE email_logins (
    user_id BIGINT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    email TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    code_hash BYTEA NOT NULL,
    encrypted_code TEXT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL DEFAULT now() + interval '10 minutes',
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts BETWEEN 0 AND 5),
    delivery_attempts INTEGER NOT NULL DEFAULT 0,
    next_delivery TIMESTAMPTZ NOT NULL DEFAULT now(),
    delivered BOOLEAN NOT NULL DEFAULT false
);
CREATE INDEX email_logins_expiry ON email_logins(expires_at);
INSERT INTO mail_templates(kind,subject,body,enabled) VALUES
('email_login','{{site}} · 邮箱登录验证码',E'您好，\n\n您正在使用邮箱验证码登录账户，请在 10 分钟内输入：\n\n{{code}}\n\n验证码仅用于本次登录，请勿向任何人透露。重新获取后以最新验证码为准。如非本人操作，请忽略本邮件。',true);
