CREATE TABLE auto_renewals (
 user_id BIGINT PRIMARY KEY REFERENCES users(id),
 enabled BOOLEAN NOT NULL DEFAULT false,
 cycle TEXT NOT NULL DEFAULT 'monthly' CHECK(cycle IN('monthly','quarterly','half_yearly','yearly')),
 version BIGINT NOT NULL DEFAULT 1,
 status TEXT NOT NULL DEFAULT 'disabled',
 message TEXT NOT NULL DEFAULT '',
 next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
 last_attempt_at TIMESTAMPTZ,
 observed_expiry TIMESTAMPTZ,
 observed_plan_id BIGINT,
 last_order_id BIGINT REFERENCES orders(id)
);
CREATE INDEX auto_renewals_due ON auto_renewals(next_attempt_at) WHERE enabled;
ALTER TABLE orders ADD COLUMN auto_renew BOOLEAN NOT NULL DEFAULT false;
INSERT INTO mail_templates(kind,subject,body) VALUES
('auto_renew_success','{{site}} · 套餐自动续费成功',E'{{name}}，您好：\n\n您的套餐「{{plan}}」已使用账户余额自动续费。\n续费周期：{{cycle}}\n扣款金额：{{amount}}\n账户余额：{{balance}}\n新的到期时间：{{expires}}\n订单号：{{order}}\n\n本次续费不重置已用流量。您可以在账户安全中关闭自动续费。'),
('auto_renew_attention','{{site}} · 自动续费需要处理',E'{{name}}，您好：\n\n套餐：{{plan}}\n到期时间：{{expires}}\n\n{{message}}\n\n本次未扣款。请在套餐到期前登录站点处理；到期后不会自动补购。');
