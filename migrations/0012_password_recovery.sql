-- Recovery has a separate namespace from registration and email changes.
CREATE TABLE password_recoveries (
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
CREATE INDEX password_recoveries_expiry ON password_recoveries(expires_at);
INSERT INTO mail_templates(kind,subject,body,enabled) VALUES
('password_reset','{{site}} · 找回密码验证码',E'您好，\n\n您正在找回账户密码，请在 10 分钟内输入以下验证码：\n\n{{code}}\n\n验证码仅用于找回密码，请勿分享给任何人。重置成功后，原登录会话将失效。如非本人操作，请忽略此邮件，您的密码不会因此改变。',true);
