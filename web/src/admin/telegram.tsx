import { Copy, Send } from "lucide-react";
import { useContext, useEffect, useState } from "react";
import { Context, Field, Message, Toggle, stamp, useData } from "../network";
type Row = Record<string, any>;
export function TelegramSettings() {
  const api = useContext(Context),
    data = useData<Row>("/admin/telegram"),
    [f, F] = useState<Row | null>(null),
    [busy, B] = useState(false),
    [err, E] = useState(""),
    [ok, O] = useState("");
  useEffect(() => {
    if (data.data) F({ ...data.data, token: "" });
  }, [data.data]);
  return (
    <section className="card settings-business">
      <h2>Telegram 设置</h2>
      <Message text={err || data.error} />
      <Message text={ok} good />
      {f && (
        <form
          className="stack-form"
          onSubmit={async (e) => {
            e.preventDefault();
            B(true);
            E("");
            O("");
            try {
              await api("/admin/telegram", "PUT", {
                enabled: f.enabled,
                guide: f.guide,
                token: f.token,
                base_url: f.base_url,
                version: f.version,
              });
              data.refresh();
              O("Telegram 配置已保存，Webhook 已同步。");
            } catch (e) {
              E((e as Error).message);
            } finally {
              B(false);
            }
          }}
        >
          <Toggle
            label="启用 Telegram 通知"
            on={f.enabled}
            set={(v) => F({ ...f, enabled: v })}
          />
          <Field label="机器人令牌">
            <input
              type="password"
              autoComplete="new-password"
              value={f.token}
              maxLength={160}
              placeholder={
                f.has_token
                  ? "已保存，留空保留现有令牌"
                  : "BotFather 提供的 Bot Token"
              }
              onChange={(e) => F({ ...f, token: e.target.value })}
            />
          </Field>
          <Field label="Webhook Base URL">
            <input
              type="url"
              value={f.base_url}
              placeholder="https://panel.example.com"
              onChange={(e) => F({ ...f, base_url: e.target.value })}
            />
          </Field>
          <p className="muted">
            这里只填写基础地址，系统会自动拼接 Telegram 的完整 Webhook
            回调路径。留空时默认使用站点网址。
          </p>
          {!f.base_url && (
            <p className="info-inline">
              当前将使用站点网址作为 Webhook Base URL：{f.effective_base_url}
            </p>
          )}
          {f.webhook_url && (
            <Field label="当前 Webhook 回调地址">
              <input readOnly value={f.webhook_url} />
            </Field>
          )}
          {f.username && <p>当前机器人：@{f.username}</p>}
          <Toggle
            label="启用 Telegram 绑定引导"
            on={f.guide}
            set={(v) => F({ ...f, guide: v })}
          />
          <p className="muted">
            开启后，未绑定用户会在面板中看到绑定入口。更换为其他机器人后，原账户需要验证邮箱解绑，再重新绑定。
          </p>
          {f.failed_notifications > 0 && (
            <p className="info-inline">
              有 {f.failed_notifications}{" "}
              条通知投递失败，请检查机器人令牌和用户聊天权限。
            </p>
          )}
          <button className="primary" disabled={busy}>
            {busy ? "正在校验机器人与 Webhook…" : "保存 Telegram 设置"}
          </button>
        </form>
      )}
    </section>
  );
}
export function TelegramGuide() {
  const d = useData<Row>("/telegram/me");
  return d.data?.enabled && d.data.guide && !d.data.binding ? (
    <div className="info-inline telegram-guide">
      <Send size={18} />
      <span>Telegram 未绑定</span>
      <a href="/app/security">去绑定</a>
    </div>
  ) : null;
}
export function TelegramAccount() {
  const api = useContext(Context),
    d = useData<Row>("/telegram/me", true),
    [key, K] = useState<Row | null>(null),
    [busy, B] = useState(false),
    [err, E] = useState(""),
    [ok, O] = useState(""),
    [code, C] = useState(""),
    [unlink, U] = useState(false),
    [until, T] = useState(0),
    [now, N] = useState(Date.now());
  useEffect(() => {
    const t = setInterval(() => N(Date.now()), 1000);
    return () => clearInterval(t);
  }, []);
  async function action(fn: () => Promise<void>) {
    B(true);
    E("");
    O("");
    try {
      await fn();
    } catch (e) {
      E((e as Error).message);
    } finally {
      B(false);
    }
  }
  const binding = d.data?.binding,
    cooldown = Math.max(0, Math.ceil((until - now) / 1000));
  return (
    <section
      className="card settings-card telegram-account"
      aria-label="Telegram 账户绑定"
    >
      <div className="section-title">
        <Send size={20} />
        <div>
          <h2>Telegram 绑定</h2>
        </div>
      </div>
      <Message text={err || d.error} />
      <Message text={ok} good />
      {binding ? (
        <>
          <dl className="telegram-binding-details">
            <div>
              <dt>Telegram ID</dt>
              <dd>{binding.telegram_id}</dd>
            </div>
            <div>
              <dt>用户名</dt>
              <dd>
                {binding.username ? "@" + binding.username : "未设置用户名"}
              </dd>
            </div>
            <div>
              <dt>绑定时间</dt>
              <dd>{stamp(binding.bound_at)}</dd>
            </div>
          </dl>
          {binding.bot_id !== d.data?.bot_id && (
            <p className="info-inline">
              站点已更换机器人，请先验证邮箱解绑，再绑定新的机器人。
            </p>
          )}
          {!unlink ? (
            <button className="secondary" onClick={() => U(true)}>
              解绑或切换 Telegram 账户
            </button>
          ) : (
            <form
              className="stack-form"
              onSubmit={(e) => {
                e.preventDefault();
                action(async () => {
                  await api("/telegram/unlink", "POST", { code });
                  K(null);
                  C("");
                  U(false);
                  O("已解除绑定，可重新绑定其他 Telegram 账户。");
                  d.refresh();
                });
              }}
            >
              <Field label="解绑邮箱验证码">
                <input
                  required
                  aria-label="解绑邮箱验证码"
                  autoComplete="one-time-code"
                  inputMode="numeric"
                  pattern="[0-9]{6}"
                  maxLength={6}
                  value={code}
                  onChange={(e) => C(e.target.value)}
                />
              </Field>
              <div className="row-actions">
                <button
                  type="button"
                  className="secondary"
                  disabled={busy || cooldown > 0}
                  onClick={() =>
                    action(async () => {
                      const r = await api<Row>(
                        "/telegram/unlink/request",
                        "POST",
                        {},
                      );
                      O(r.message);
                      T(Date.now() + 60000);
                    })
                  }
                >
                  {cooldown ? `${cooldown} 秒后重发` : "发送解绑验证码"}
                </button>
                <button className="primary" disabled={busy}>
                  验证邮箱并解绑
                </button>
                <button
                  type="button"
                  className="text-button"
                  onClick={() => {
                    U(false);
                    C("");
                  }}
                >
                  取消
                </button>
              </div>
            </form>
          )}
        </>
      ) : d.data?.enabled ? (
        <>
          <button
            className="primary"
            disabled={busy}
            onClick={() =>
              action(async () => {
                K(await api<Row>("/telegram/bind-key", "POST", {}));
              })
            }
          >
            {key ? "重新生成绑定密钥" : "生成 Telegram 绑定密钥"}
          </button>
          {key && (
            <>
              <Field label="一次性绑定密钥">
                <input readOnly value={key.key} />
              </Field>
              <div className="row-actions">
                <a
                  className="secondary"
                  href={key.url}
                  target="_blank"
                  rel="noreferrer"
                >
                  打开机器人并绑定
                </a>
                <button
                  className="text-button"
                  onClick={() =>
                    action(async () => {
                      await navigator.clipboard.writeText("/start " + key.key);
                      O("绑定命令已复制");
                    })
                  }
                >
                  <Copy size={16} />
                  复制绑定命令
                </button>
              </div>
              <p className="muted">
                密钥 10 分钟内有效，仅可使用一次。在 Telegram
                中点击“开始”完成绑定。
              </p>
            </>
          )}
        </>
      ) : (
        <p className="muted">站点尚未启用 Telegram。</p>
      )}
    </section>
  );
}
