ALTER TABLE plans ADD COLUMN listed BOOLEAN NOT NULL DEFAULT true, ADD COLUMN version BIGINT NOT NULL DEFAULT 1;
ALTER TABLE nodes ADD COLUMN multiplier_bps INT NOT NULL DEFAULT 10000 CHECK(multiplier_bps BETWEEN 0 AND 1000000);
ALTER TABLE grants ADD COLUMN reset_anchor TIMESTAMPTZ NOT NULL DEFAULT now(), ADD COLUMN reset_index INT NOT NULL DEFAULT 1, ADD COLUMN next_reset_at TIMESTAMPTZ NOT NULL DEFAULT (now()+interval '1 month'), ADD COLUMN credit_cents BIGINT NOT NULL DEFAULT 0, ADD COLUMN credit_start TIMESTAMPTZ NOT NULL DEFAULT now(), ADD COLUMN credit_end TIMESTAMPTZ NOT NULL DEFAULT now();
UPDATE grants SET reset_anchor=created_at,next_reset_at=created_at+interval '1 month';
CREATE TABLE operation_settings(id BOOLEAN PRIMARY KEY DEFAULT true CHECK(id), config JSONB NOT NULL DEFAULT '{}', version BIGINT NOT NULL DEFAULT 1);
INSERT INTO operation_settings(id) VALUES(true);
CREATE TABLE coupons(id BIGSERIAL PRIMARY KEY,code TEXT NOT NULL UNIQUE,name TEXT NOT NULL,kind TEXT NOT NULL CHECK(kind IN('first_month','recurring')),discount_bps INT NOT NULL CHECK(discount_bps BETWEEN 1 AND 10000),plan_ids BIGINT[] NOT NULL DEFAULT '{}',max_uses INT NOT NULL CHECK(max_uses BETWEEN 1 AND 1000000),per_user INT NOT NULL DEFAULT 1 CHECK(per_user BETWEEN 1 AND 10000),starts_at TIMESTAMPTZ NOT NULL,expires_at TIMESTAMPTZ NOT NULL,enabled BOOLEAN NOT NULL DEFAULT true,CHECK(expires_at>starts_at));
ALTER TABLE grants ADD COLUMN coupon_id BIGINT REFERENCES coupons(id);
ALTER TABLE orders ADD COLUMN base_cents BIGINT NOT NULL DEFAULT 0, ADD COLUMN discount_cents BIGINT NOT NULL DEFAULT 0, ADD COLUMN credit_cents BIGINT NOT NULL DEFAULT 0, ADD COLUMN coupon_id BIGINT REFERENCES coupons(id), ADD COLUMN expected_grant BIGINT REFERENCES grants(id), ADD COLUMN balance_cents BIGINT NOT NULL DEFAULT 0, ADD COLUMN external_cents BIGINT NOT NULL DEFAULT 0, ADD COLUMN expires_at TIMESTAMPTZ NOT NULL DEFAULT (now()+interval '30 minutes');
UPDATE orders SET base_cents=amount_cents;
CREATE TABLE payment_methods(id BIGSERIAL PRIMARY KEY,name TEXT NOT NULL,type TEXT NOT NULL CHECK(type IN('alipay','wxpay')),gateway TEXT NOT NULL,pid TEXT NOT NULL,secret TEXT NOT NULL,enabled BOOLEAN NOT NULL DEFAULT true,version BIGINT NOT NULL DEFAULT 1);
CREATE TABLE payment_attempts(id UUID PRIMARY KEY,order_id BIGINT NOT NULL UNIQUE REFERENCES orders(id),method_id BIGINT NOT NULL REFERENCES payment_methods(id),config JSONB NOT NULL,amount_cents BIGINT NOT NULL CHECK(amount_cents>0),held_cents BIGINT NOT NULL CHECK(held_cents>=0),status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN('pending','cancelled','paid','credited')),trade_no TEXT,created_at TIMESTAMPTZ NOT NULL DEFAULT now(),settled_at TIMESTAMPTZ);
CREATE UNIQUE INDEX payment_trade_unique ON payment_attempts((config->>'gateway'),(config->>'pid'),trade_no) WHERE trade_no IS NOT NULL;
ALTER TABLE usage_cursors ADD COLUMN node_id BIGINT NOT NULL DEFAULT 0, ADD COLUMN multiplier_bps INT NOT NULL DEFAULT 10000;
ALTER TABLE usage_cursors DROP CONSTRAINT usage_cursors_pkey;
ALTER TABLE usage_cursors ADD PRIMARY KEY(server_id,run_id,grant_id,node_id);
CREATE TABLE daily_usage(day DATE NOT NULL,user_id BIGINT NOT NULL REFERENCES users(id),node_id BIGINT NOT NULL DEFAULT 0,upload BIGINT NOT NULL DEFAULT 0,download BIGINT NOT NULL DEFAULT 0,billed_upload BIGINT NOT NULL DEFAULT 0,billed_download BIGINT NOT NULL DEFAULT 0,PRIMARY KEY(day,user_id,node_id));
CREATE TABLE node_online(node_id BIGINT NOT NULL REFERENCES nodes(id),user_id BIGINT NOT NULL REFERENCES users(id),last_seen TIMESTAMPTZ NOT NULL DEFAULT now(),PRIMARY KEY(node_id,user_id));
CREATE TABLE access_rules(id BIGSERIAL PRIMARY KEY,name TEXT NOT NULL,kind TEXT NOT NULL CHECK(kind IN('domain','domain_suffix','port')),values JSONB NOT NULL,node_ids BIGINT[] NOT NULL DEFAULT '{}',enabled BOOLEAN NOT NULL DEFAULT true);
CREATE TABLE tickets(id BIGSERIAL PRIMARY KEY,user_id BIGINT NOT NULL REFERENCES users(id),subject TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'open' CHECK(status IN('open','answered','closed')),created_at TIMESTAMPTZ NOT NULL DEFAULT now(),updated_at TIMESTAMPTZ NOT NULL DEFAULT now());
CREATE TABLE ticket_messages(id BIGSERIAL PRIMARY KEY,ticket_id BIGINT NOT NULL REFERENCES tickets(id),user_id BIGINT NOT NULL REFERENCES users(id),body TEXT NOT NULL,created_at TIMESTAMPTZ NOT NULL DEFAULT now());
CREATE TABLE documents(id BIGSERIAL PRIMARY KEY,title TEXT NOT NULL,body TEXT NOT NULL,published BOOLEAN NOT NULL DEFAULT false,sort_order INT NOT NULL DEFAULT 0,updated_at TIMESTAMPTZ NOT NULL DEFAULT now());
INSERT INTO documents(title,body,published) VALUES('快速开始','1. 在购买套餐中选择套餐与支付周期。\n2. 创建订单并完成支付。\n3. 在我的订阅中选择客户端，复制订阅链接导入。\n4. 请妥善保管订阅链接，泄露后在账户中重新生成。',true),('流量与续费说明','流量默认按购买套餐的日期每月重置。续费只延长有效期，不会清空已用流量。购买流量重置会立即清零；更换套餐会按新套餐重新开始计算。节点倍率会影响扣除的套餐流量。',true);
CREATE TABLE mail_templates(kind TEXT PRIMARY KEY,subject TEXT NOT NULL,body TEXT NOT NULL,enabled BOOLEAN NOT NULL DEFAULT true);
INSERT INTO mail_templates VALUES
('verification','{{site}} · 邮箱验证码','您好，您的验证码为 {{code}}，10 分钟内有效。\n用途：{{purpose}}。请勿分享验证码。\n{{url}}',true),
('notice','{{site}} · 站点通知','您好 {{name}}：\n{{message}}\n访问站点：{{url}}',true),
('expiry','{{site}} · 套餐到期提醒','您好 {{name}}，您的 {{plan}} 将于 {{expires}} 到期。请前往我的订阅续费。\n{{url}}',true),
('traffic','{{site}} · 流量提醒','您好 {{name}}，您的 {{plan}} 已使用至少 80% 的本期流量，可购买流量重置。\n{{url}}',true),
('login','{{site}} · 登录提醒','您好 {{name}}，您的账户于 {{time}} 登录，IP：{{ip}}。若非本人操作，请修改密码并撤销会话。\n{{url}}',true);
CREATE TABLE mail_jobs(id BIGSERIAL PRIMARY KEY,dedupe TEXT NOT NULL UNIQUE,recipient TEXT NOT NULL,subject TEXT NOT NULL,body TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'pending',attempts INT NOT NULL DEFAULT 0,next_at TIMESTAMPTZ NOT NULL DEFAULT now(),created_at TIMESTAMPTZ NOT NULL DEFAULT now());
CREATE TABLE email_changes(user_id BIGINT PRIMARY KEY REFERENCES users(id),email TEXT NOT NULL,code_hash BYTEA NOT NULL,expires_at TIMESTAMPTZ NOT NULL,attempts INT NOT NULL DEFAULT 0);
CREATE TABLE node_grants(server_id BIGINT NOT NULL REFERENCES servers(id),node_id BIGINT NOT NULL REFERENCES nodes(id),grant_id BIGINT NOT NULL REFERENCES grants(id),multiplier_bps INT NOT NULL,PRIMARY KEY(server_id,node_id,grant_id,multiplier_bps));
