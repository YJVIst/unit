import { RichText, RichTextPreview } from "../rich-text";
import {
  BookOpen,
  ChevronRight,
  Mail,
  Moon,
  Plus,
  Sun,
  Ticket,
} from "lucide-react";
import { useContext, useEffect, useRef, useState } from "react";
import {
  Toggle as BaseToggle,
  bytes,
  Context,
  Field,
  Heading,
  ListPager,
  Message,
  Modal,
  stamp,
  useData,
} from "../network";
import { usePageSize } from "../pagination";
import { fromLocalTime, localTime } from "../time";
import { WithdrawalReview } from "./wallet";
import { MailNotice } from "./mail-notice";
import { planCycles as cycles } from "../plan-prices";
type Row = Record<string, any>;
function Toggle({
  label,
  checked,
  onChange,
}: {
  label: string;
  checked: boolean;
  onChange: (v: boolean) => void;
}) {
  return <BaseToggle label={label} on={checked} set={onChange} />;
}
export const money = (n: number) => "¥" + (n / 100).toFixed(2);
const go = (path: string) => {
  history.pushState({}, "", path);
  window.dispatchEvent(new PopStateEvent("popstate"));
};
export function ThemeButton() {
  const [dark, set] = useState(
    () => localStorage.getItem("astriva-color") === "dark",
  );
  useEffect(() => {
    document.documentElement.dataset.mode = dark ? "dark" : "light";
    localStorage.setItem("astriva-color", dark ? "dark" : "light");
  }, [dark]);
  return (
    <button
      className="theme-switch secondary"
      aria-label={dark ? "切换白天模式" : "切换黑夜模式"}
      onClick={() => set(!dark)}
    >
      {dark ? <Sun size={17} /> : <Moon size={17} />}
      <span>{dark ? "白天" : "黑夜"}</span>
    </button>
  );
}
export function OperationsSettings({
  appearance = false,
}: {
  appearance?: boolean;
}) {
  const api = useContext(Context),
    data = useData<Row>("/operation-settings"),
    [f, set] = useState<Row | null>(null),
    [err, E] = useState(""),
    [ok, O] = useState(""),
    [busy, B] = useState(false);
  useEffect(() => {
    if (data.data) set(data.data.config);
  }, [data.data]);
  return (
    <section className="card settings-business">
      <h2>{appearance ? "站点图标与外观" : "订阅设置"}</h2>
      <Message text={err || data.error} />
      <Message text={ok} good />
      {f && (
        <form
          className="stack-form"
          onSubmit={async (e) => {
            e.preventDefault();
            B(true);
            E("");
            try {
              await api("/operation-settings", "PUT", {
                config: f,
                version: data.data?.version,
              });
              data.refresh();
              O("设置已保存");
              window.dispatchEvent(new Event("site-settings-changed"));
            } catch (e) {
              E((e as Error).message);
            } finally {
              B(false);
            }
          }}
        >
          {appearance ? (
            <>
              <Field
                label="站点图标"
                hint="PNG / JPEG / WebP，最大 64 KiB。建议正方形。"
              >
                <input
                  type="file"
                  accept="image/png,image/jpeg,image/webp"
                  onChange={async (e) => {
                    const file = e.target.files?.[0];
                    if (!file) return;
                    if (file.size > 65536) {
                      E("图标不能超过 64 KiB");
                      return;
                    }
                    const reader = new FileReader();
                    reader.onload = () =>
                      set({ ...f, icon: String(reader.result) });
                    reader.readAsDataURL(file);
                  }}
                />
              </Field>
              {f.icon && (
                <div className="icon-preview">
                  <img src={f.icon} alt="站点图标预览" />
                  <button
                    type="button"
                    className="text-button"
                    onClick={() => set({ ...f, icon: "" })}
                  >
                    恢复默认图标
                  </button>
                </div>
              )}
              <p className="muted">
                全站使用统一外观，用户可通过页面顶部切换白天与黑夜模式。
              </p>
            </>
          ) : (
            <>
              <Toggle
                label="允许用户重置订阅链接与节点密码"
                checked={f.allow_rotate}
                onChange={(v) => set({ ...f, allow_rotate: v })}
              />
              <Field label="每月流量重置方式">
                <select
                  value={f.reset_mode}
                  onChange={(e) => set({ ...f, reset_mode: e.target.value })}
                >
                  <option value="anniversary">按首次购买日（默认）</option>
                  <option value="calendar">
                    每个自然月 1 日 00:00（HKT，UTC+8）
                  </option>
                </select>
              </Field>
              <Toggle
                label="更换套餐时启用折抵"
                checked={f.proration}
                onChange={(v) => set({ ...f, proration: v })}
              />
              <p className="muted">
                折抵 = 原订阅未到期实付价值 ×
                本期剩余流量比例，上限为新订单优惠后的价格。历史未记录的实付金额与管理员赠送套餐不折抵；剩余折抵不提现。续费不重置流量，更换套餐立即清零，主动流量重置不改变购买日。
              </p>
            </>
          )}
          <button className="primary" disabled={busy}>
            保存{appearance ? "外观" : "订阅设置"}
          </button>
        </form>
      )}
    </section>
  );
}
export function IncomeOverview() {
  const [range, R] = useState("today"),
    data = useData<Row>("/admin/overview?range=" + range, true);
  return (
    <section className="operations-overview">
      <div className="card-heading">
        <h2>流量排行 · TOP 5</h2>
        <select
          aria-label="流量排行日期"
          value={range}
          onChange={(e) => R(e.target.value)}
        >
          <option value="today">今天</option>
          <option value="yesterday">昨天</option>
          <option value="7d">近 7 天</option>
        </select>
      </div>
      <div className="rank-grid">
        {[
          ["节点流量", "nodes", "实际传输流量"],
          ["用户流量", "users", "倍率后计费流量"],
        ].map(([title, key, desc]) => (
          <section className="card rank-card" key={key}>
            <h3>{title}</h3>
            <p>{desc} · HKT（UTC+8）</p>
            {data.data?.[key].map((r: Row, i: number) => (
              <div className="rank-row" key={r.id}>
                <b>{i + 1}</b>
                <span>{r.name}</span>
                <strong>{bytes(r.bytes)}</strong>
              </div>
            ))}
            {!data.data?.[key].length && (
              <p className="muted">该日期暂无流量记录</p>
            )}
          </section>
        ))}
      </div>
    </section>
  );
}
export function TrafficPage({ userId }: { userId?: number }) {
  const [month, M] = useState(
      new Date()
        .toLocaleDateString("en-CA", { timeZone: "Asia/Hong_Kong" })
        .slice(0, 7),
    ),
    data = useData<Row>(
      (userId ? `/admin/users/${userId}/traffic` : "/traffic") +
        "?month=" +
        month,
      true,
    );
  const max = Math.max(
    1,
    ...(data.data?.items || []).map((r: Row) => Math.max(r.upload, r.download)),
  );
  return (
    <>
      <Heading
        title="流量明细"
        sub="每日汇总 · HKT（UTC+8）。上传与下载为实际流量，计费量包含节点倍率。"
      />
      <section className="card traffic-total">
        <span>本月累计计费流量</span>
        <strong>{bytes(data.data?.current_month_bytes || 0)}</strong>
        <Field label="查看月份">
          <input
            type="month"
            value={month}
            onChange={(e) => M(e.target.value)}
          />
        </Field>
      </section>
      <Message text={data.error} />
      <section className="card">
        <div className="traffic-legend">
          <span className="upload-dot">上传</span>
          <span className="download-dot">下载</span>
        </div>
        {data.data?.items.map((r: Row) => (
          <div className="traffic-day" key={r.day}>
            <b>{r.day}</b>
            <div>
              <div className="traffic-meter upload">
                <progress value={r.upload} max={max} />
                <span>↑ {bytes(r.upload)}</span>
              </div>
              <div className="traffic-meter download">
                <progress value={r.download} max={max} />
                <span>↓ {bytes(r.download)}</span>
              </div>
            </div>
            <small>计费 {bytes(r.billed)}</small>
          </div>
        ))}
        {!data.data?.items.length && (
          <div className="empty">
            该月暂无流量记录。历史版本未记录的每日流量不会补造。
          </div>
        )}
      </section>
    </>
  );
}
function ProrationDetails({ value }: { value: Row }) {
  if (!value?.enabled) return null;
  const quota = Number(value.basis?.quota_bytes || 0);
  const left = Math.max(
    0,
    quota - Number(value.upload || 0) - Number(value.download || 0),
  );
  return (
    <div className="info-inline proration-details" aria-label="折抵计算明细">
      <div>原套餐：{value.source_plan}</div>
      <div>剩余期限实付价值：{money(value.remaining_value_cents || 0)}</div>
      <div>
        本期剩余流量：{bytes(left)} / {bytes(quota)}（
        {quota > 0 ? ((left / quota) * 100).toFixed(2) : "0.00"}%）
      </div>
      <div>可折抵金额：{money(value.available_cents || 0)}</div>
      {value.capped && (
        <div>
          本单最多折抵 {money(value.applied_cents)}，超出部分不转入余额。
        </div>
      )}
      <small>
        付款前若原套餐用量或授权变化，折抵将重新校验。未付款时仍保留原套餐。
      </small>
    </div>
  );
}
export function PurchaseModal({
  plan,
  cycle: initial = "",
  close,
  done,
}: {
  plan: Row;
  cycle?: string;
  close: () => void;
  done: (id: number) => void;
}) {
  const api = useContext(Context),
    [cycle, C] = useState(initial),
    [coupon, Q] = useState(""),
    [quote, S] = useState<Row | null>(null),
    [couponLocked, setCouponLocked] = useState(false),
    [err, E] = useState(""),
    [busy, B] = useState(false),
    [key] = useState(crypto.randomUUID());
  const quoteSequence = useRef(0);
  useEffect(() => {
    const sequence = ++quoteSequence.current;
    S(null);
    if (!cycle) return;
    let alive = true;
    api<Row>("/orders/quote", "POST", { plan_id: plan.id, cycle, coupon: "" })
      .then((v) => {
        if (alive && sequence === quoteSequence.current) {
          S(v);
          setCouponLocked(!!v.coupon_locked);
        }
      })
      .catch((e) => {
        if (alive && sequence === quoteSequence.current) E(e.message);
      });
    return () => {
      alive = false;
    };
  }, [cycle, plan.id, api]);
  return (
    <Modal title={"选择周期 · " + plan.name} close={close}>
      <form
        className="stack-form"
        onSubmit={async (e) => {
          e.preventDefault();
          B(true);
          E("");
          try {
            if (!quote) throw Error("请先选择周期并验证价格");
            const latest = await api<Row>("/orders/quote", "POST", {
              plan_id: plan.id,
              cycle,
              coupon,
            });
            if (
              latest.amount_cents !== quote.amount_cents ||
              latest.credit_cents !== quote.credit_cents ||
              latest.kind !== quote.kind
            ) {
              S(latest);
              setCouponLocked(!!latest.coupon_locked);
              E("套餐或折抵金额已变化，请核对更新后的金额，再点击创建订单。");
              return;
            }
            const o = await api<Row>("/orders", "POST", {
              plan_id: plan.id,
              cycle,
              coupon,
              idempotency: key,
              expected_amount_cents: quote.amount_cents,
            });
            done(o.id);
          } catch (e) {
            E((e as Error).message);
            try {
              const fresh = await api<Row>("/orders/quote", "POST", {
                plan_id: plan.id,
                cycle,
                coupon,
              });
              S(fresh);
              setCouponLocked(!!fresh.coupon_locked);
            } catch {
              S(null);
            }
          } finally {
            B(false);
          }
        }}
      >
        <Message text={err} />
        <p className="muted">
          续费仅延长有效期；主动重置与更换套餐会清零已用流量。下单后 30
          分钟内完成支付。
        </p>
        <div className="cycle-picker">
          {Object.entries(cycles)
            .filter(
              ([k]) =>
                plan.prices?.[k] != null &&
                !(plan.one_time && k === "one_time"),
            )
            .map(([k, t]) => (
              <button
                key={k}
                type="button"
                disabled={busy}
                className={"cycle-choice " + (cycle === k ? "selected" : "")}
                onClick={() => {
                  if (cycle === k) return;
                  ++quoteSequence.current;
                  S(null);
                  C(k);
                  Q("");
                  E("");
                }}
              >
                <span>{t}</span>
                <b>{money(plan.prices[k])}</b>
              </button>
            ))}
        </div>
        {!couponLocked && (
          <Field label="优惠码（可选）">
            <input
              value={coupon}
              maxLength={64}
              disabled={busy}
              onChange={(e) => {
                ++quoteSequence.current;
                Q(e.target.value);
                S(null);
              }}
            />
          </Field>
        )}
        <button
          type="button"
          className="secondary"
          disabled={!cycle || busy}
          onClick={async () => {
            B(true);
            E("");
            const sequence = ++quoteSequence.current;
            try {
              const result = await api<Row>("/orders/quote", "POST", {
                plan_id: plan.id,
                cycle,
                coupon,
              });
              if (sequence === quoteSequence.current) S(result);
            } catch (e) {
              if (sequence === quoteSequence.current) {
                E((e as Error).message);
                S(null);
              }
            } finally {
              B(false);
            }
          }}
        >
          验证优惠并计算价格
        </button>
        {quote?.kind === "change" && (
          <ProrationDetails value={quote.proration} />
        )}
        {quote && (
          <div className="order-breakdown">
            <div>
              <span>周期原价</span>
              <b>{money(quote.base_cents)}</b>
            </div>
            <div>
              <span>优惠券减免</span>
              <span>−{money(quote.discount_cents)}</span>
            </div>
            <div>
              <span>原套餐折抵</span>
              <span>−{money(quote.credit_cents)}</span>
            </div>
            <div>
              <strong>应付金额</strong>
              <strong>{money(quote.amount_cents)}</strong>
            </div>
            {quote.coupon_id && (
              <small>
                {["recurring", "renewal_recurring"].includes(quote.coupon_kind)
                  ? "已应用长期优惠，续费自动沿用，不支持填写其他优惠券。"
                  : quote.coupon_kind === "renewal"
                    ? "续费优惠仅用于本单，不与其他优惠叠加。"
                    : "已应用首月优惠。"}
              </small>
            )}
          </div>
        )}
        <button className="primary" disabled={!quote || busy}>
          创建订单
        </button>
      </form>
    </Modal>
  );
}
export function CheckoutPage() {
  const api = useContext(Context),
    id = new URLSearchParams(location.search).get("id"),
    orders = useData<Row>("/orders", true),
    methods = useData<Row>("/payment-methods"),
    wallet = useData<Row>("/wallet"),
    [method, M] = useState(0),
    [useBalance, U] = useState(true),
    [err, E] = useState(""),
    [busy, B] = useState(false),
    [result, S] = useState<Row | null>(null);
  const o = orders.data?.items.find((o: Row) => String(o.id) === id),
    locked = !!o?.payment_method_id && o?.payment_status === "pending",
    held = locked
      ? o.balance_cents
      : useBalance && o?.kind !== "topup"
        ? Math.min(wallet.data?.balance_cents || 0, o?.amount_cents || 0)
        : 0,
    feeBps =
      locked || o?.status !== "pending"
        ? o?.fee_bps || 0
        : methods.data?.items.find((m: Row) => m.id === method)?.fee_bps || 0,
    fee =
      locked || o?.status !== "pending"
        ? o?.fee_cents || 0
        : o?.kind !== "topup" && (o?.amount_cents || 0) > held
          ? Math.floor(((o?.amount_cents || 0) * feeBps + 5000) / 10000)
          : 0,
    remaining = locked ? o.external_cents : (o?.amount_cents || 0) - held + fee;

  return (
    <>
      <Heading
        title="选择支付方式"
        sub="仅服务端确认到账后开通套餐。支付完成后返回订单列表查看结果。"
      />
      <Message text={err || orders.error || methods.error} />
      {o ? (
        <section className="card checkout-card">
          <p className="muted mono">订单号：{o.number}</p>
          <h2>
            {o.plan_name} · {cycles[o.cycle]}
          </h2>
          <div className="checkout-amount">{money(o.amount_cents + fee)}</div>
          {o.kind === "change" && (
            <>
              <ProrationDetails value={o.proration_snapshot} />
              <div className="order-breakdown">
                <div>
                  <span>周期原价</span>
                  <b>{money(o.base_cents)}</b>
                </div>
                <div>
                  <span>优惠券减免</span>
                  <b>−{money(o.discount_cents)}</b>
                </div>
                <div>
                  <span>原套餐折抵</span>
                  <b>−{money(o.credit_cents)}</b>
                </div>
              </div>
            </>
          )}
          {o.cancel_reason && <p className="info-inline">{o.cancel_reason}</p>}
          {o.payment_status === "credited" && (
            <p className="info-inline">
              第三方到账款项已转入账户余额，可重新下单使用。
            </p>
          )}
          {o.status !== "pending" ? (
            <p>
              订单已{o.status === "paid" ? "支付" : "取消"}，请返回订单列表。
            </p>
          ) : (
            <>
              {locked ? (
                <p className="info-inline">
                  已锁定支付方式：{o.payment_method_name}
                  。余额与应付金额以本订单为准；如需更换支付方式，请取消后重新下单。
                </p>
              ) : o.kind !== "topup" ? (
                <Toggle
                  label={
                    "使用余额抵扣（可用 " +
                    money(wallet.data?.balance_cents || 0) +
                    "）"
                  }
                  checked={useBalance}
                  onChange={U}
                />
              ) : (
                <p className="muted">余额充值仅支持在线支付。</p>
              )}
              <div className="order-breakdown">
                <div>
                  <span>{o.kind === "topup" ? "充值金额" : "套餐金额"}</span>
                  <b>{money(o.amount_cents)}</b>
                </div>
                {fee > 0 && (
                  <div>
                    <span>支付手续费（{feeBps / 100}%）</span>
                    <b>+{money(fee)}</b>
                  </div>
                )}
                <div>
                  <span>余额抵扣</span>
                  <b>{money(held)}</b>
                </div>
                <div>
                  <span>需在线支付</span>
                  <b>{money(remaining)}</b>
                </div>
              </div>
              {remaining > 0 && !locked && (
                <div className="payment-options">
                  {methods.data?.items
                    .filter((m: Row) => m.enabled !== false)
                    .map((m: Row) => (
                      <label
                        key={m.id}
                        className={
                          "payment-option " +
                          (method === m.id ? "selected" : "")
                        }
                      >
                        <input
                          type="radio"
                          name="payment"
                          checked={method === m.id}
                          onChange={() => M(m.id)}
                        />
                        <span className={"payment-logo " + m.type}>
                          {m.type === "alipay" ? "支" : "微"}
                        </span>
                        <b>
                          {m.name}
                          {m.fee_bps > 0 && o.kind !== "topup" && (
                            <small>手续费 {m.fee_bps / 100}%</small>
                          )}
                        </b>
                      </label>
                    ))}
                  {!methods.data?.items.length && (
                    <p>暂未配置在线支付方式，请联系管理员。</p>
                  )}
                </div>
              )}
              <button
                className="primary"
                disabled={busy || (remaining > 0 && !method && !locked)}
                onClick={async () => {
                  B(true);
                  E("");
                  try {
                    const r = await api<Row>(
                      "/orders/" + o.id + "/checkout",
                      "POST",
                      {
                        method_id: locked ? o.payment_method_id : method,
                        use_balance: useBalance,
                        expected_external_cents: remaining,
                      },
                    );
                    if (r.paid) go("/app/orders");
                    else {
                      S(r);
                      orders.refresh();
                    }
                  } catch (e) {
                    E((e as Error).message);
                    methods.refresh();
                    wallet.refresh();
                    orders.refresh();
                  } finally {
                    B(false);
                  }
                }}
              >
                {busy
                  ? "处理中…"
                  : locked
                    ? "继续支付"
                    : remaining === 0
                      ? o.amount_cents === 0
                        ? "确认零元开通"
                        : "确认余额支付"
                      : "确认并前往支付"}
              </button>
              {result && (
                <div className="payment-redirect">
                  <p>
                    已锁定余额 {money(result.held_cents)}，在线支付{" "}
                    {money(result.external_cents)}
                    。若取消或超时，锁定余额自动退回。
                  </p>
                  <a className="primary" href={result.url} rel="noreferrer">
                    打开安全收银台
                  </a>
                  <small>返回网页不代表到账，请以订单状态为准。</small>
                </div>
              )}
            </>
          )}
          {o.status === "cancelled" && o.kind === "change" && (
            <a className="secondary" href="/app/plans">
              重新选择套餐
            </a>
          )}
          <button className="text-button" onClick={() => go("/app/orders")}>
            返回我的订单
          </button>
        </section>
      ) : (
        <section className="card">
          {orders.data ? "未找到订单，请在订单列表进入支付。" : "正在读取订单…"}
        </section>
      )}
    </>
  );
}
export function EmailChange() {
  const api = useContext(Context),
    [email, E] = useState(""),
    [password, P] = useState(""),
    [code, C] = useState(""),
    [message, M] = useState(""),
    [err, R] = useState(""),
    [busy, B] = useState(false);
  async function run(confirm: boolean) {
    B(true);
    R("");
    try {
      await api("/email/" + (confirm ? "change" : "change-code"), "POST", {
        email,
        password,
        code,
      });
      if (confirm) {
        location.assign("/login");
      } else M("验证码已发送至新邮箱，有效期 10 分钟。");
    } catch (e) {
      R((e as Error).message);
    } finally {
      B(false);
    }
  }
  return (
    <section className="card settings-business">
      <h2>修改邮箱</h2>
      <p>
        新邮箱需满足站点白名单与别名规则，并通过验证码验证。修改后所有会话失效，请使用新邮箱重新登录。
      </p>
      <Message text={err} />
      <Message text={message} good />
      <form
        className="stack-form"
        onSubmit={(e) => {
          e.preventDefault();
          void run(true);
        }}
      >
        <Field label="新邮箱">
          <input
            required
            type="email"
            autoComplete="email"
            value={email}
            onChange={(e) => E(e.target.value)}
          />
        </Field>
        <Field label="验证当前密码">
          <input
            required
            type="password"
            autoComplete="current-password"
            value={password}
            onChange={(e) => P(e.target.value)}
          />
        </Field>
        <button
          type="button"
          className="secondary"
          disabled={busy || !email || !password}
          onClick={() => void run(false)}
        >
          发送新邮箱验证码
        </button>
        <Field label="新邮箱验证码">
          <input
            required
            inputMode="numeric"
            pattern="[0-9]{6}"
            maxLength={6}
            value={code}
            onChange={(e) => C(e.target.value)}
          />
        </Field>
        <button className="primary" disabled={busy}>
          验证并修改邮箱
        </button>
      </form>
    </section>
  );
}
const priorityName = ["低", "普通", "高"];
export function TicketsPage({ admin = false }: { admin?: boolean }) {
  const [size, setPageSize] = usePageSize("tickets");
  const api = useContext(Context),
    [filter, F] = useState(admin ? "processing" : "all"),
    [page, P] = useState(1),
    data = useData<Row>(
      `/tickets?status=${filter}&page=${page}&page_size=${size}&scope=${admin ? "all" : "mine"}`,
      true,
    ),
    [id, S] = useState<number | null>(() => {
      const n = Number(new URLSearchParams(location.search).get("ticket"));
      return Number.isSafeInteger(n) && n > 0 ? n : null;
    }),
    [detail, D] = useState<Row | null>(null),
    [subject, T] = useState(""),
    [body, V] = useState(""),
    [priority, Q] = useState(1),
    [err, E] = useState(""),
    [older, Older] = useState<Row[]>([]),
    [more, More] = useState<boolean | null>(null),
    [loadingEarlier, LoadingEarlier] = useState(false),
    [busy, B] = useState(false),
    thread = useRef<HTMLDivElement>(null),
    follow = useRef(true);
  useEffect(() => {
    D(null);
    V("");
    T("");
    E("");
    Q(1);
    Older([]);
    More(null);
    follow.current = true;
    if (!id) return;
    let alive = true,
      running = false;
    const load = async () => {
      if (running) return;
      running = true;
      try {
        const r = await api<Row>("/tickets/" + id);
        if (alive) D(r);
      } catch (e) {
        if (alive) E((e as Error).message);
      } finally {
        running = false;
      }
    };
    void load();
    const timer = setInterval(load, 5000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [id, api]);
  useEffect(() => {
    const el = thread.current;
    if (el && follow.current) el.scrollTop = el.scrollHeight;
  }, [id, detail?.messages?.at(-1)?.id]);
  useEffect(() => {
    F(admin ? "processing" : "all");
    P(1);
  }, [admin]);
  const messages = Array.from(
    new Map(
      [...older, ...(detail?.messages ?? [])].map((m: Row) => [m.id, m]),
    ).values(),
  ).sort((a, b) => a.id - b.id);
  const activeTicket = useRef(id);
  activeTicket.current = id;
  async function loadEarlier() {
    if (loadingEarlier || !messages.length) return;
    LoadingEarlier(true);
    const current = id;
    try {
      const r = await api<Row>(`/tickets/${id}?before=${messages[0].id}`);
      if (activeTicket.current !== current) return;
      const el = thread.current,
        height = el?.scrollHeight ?? 0,
        top = el?.scrollTop ?? 0;
      Older([...r.messages, ...messages]);
      More(r.has_earlier);
      requestAnimationFrame(() => {
        if (el) el.scrollTop = top + el.scrollHeight - height;
      });
    } catch (e) {
      if (activeTicket.current === current) E((e as Error).message);
    } finally {
      LoadingEarlier(false);
    }
  }
  async function reply(close = false) {
    if (busy) return;
    B(true);
    E("");
    try {
      const r = await api<Row>("/tickets/" + id, "POST", {
        subject,
        body,
        close,
        priority,
      });
      follow.current = true;
      V("");
      T("");
      if (id !== r.id) S(r.id);
      else D(await api("/tickets/" + r.id));
      data.refresh();
    } catch (e) {
      E((e as Error).message);
    } finally {
      B(false);
    }
  }
  const closeModal = () => {
    if (!busy) {
      S(null);
      if (location.search) history.replaceState({}, "", location.pathname);
    }
  };
  return (
    <>
      <Heading
        title={admin ? "工单管理" : "我的工单"}
        sub={
          admin
            ? "优先处理高优先级工单，同优先级按最近更新时间排列。"
            : undefined
        }
      >
        {!admin && data.data?.can_create && (
          <button className="primary" onClick={() => S(0)}>
            <Plus size={16} />
            新建工单
          </button>
        )}
      </Heading>
      <Message text={err || data.error} />
      <div className="ticket-filters" role="group" aria-label="工单状态筛选">
        {(admin
          ? ["processing", "closed"]
          : ["all", "processing", "closed"]
        ).map((k) => (
          <button
            key={k}
            className={filter === k ? "primary" : "secondary"}
            aria-pressed={filter === k}
            onClick={() => {
              F(k);
              P(1);
            }}
          >
            {{ all: "全部工单", processing: "处理中", closed: "已关闭" }[k]}{" "}
            <span>{data.data?.counts?.[k] ?? 0}</span>
          </button>
        ))}
      </div>
      <section className="card">
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>编号</th>
                <th>主题</th>
                {admin && <th>用户</th>}
                <th>优先级</th>
                <th>状态</th>
                <th>最近更新</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {data.data?.items.map((t: Row) => (
                <tr key={t.id}>
                  <td>#{t.id}</td>
                  <td>
                    {t.withdrawal && <span className="badge amber">提现</span>}{" "}
                    {t.subject}
                  </td>
                  {admin && <td>{t.email}</td>}
                  <td>
                    <span
                      className={
                        "badge " +
                        (t.priority === 2
                          ? "red"
                          : t.priority === 1
                            ? "blue"
                            : "")
                      }
                    >
                      {priorityName[t.priority]}
                    </span>
                  </td>
                  <td>
                    <span
                      className={
                        "badge " + (t.status === "closed" ? "" : "blue")
                      }
                    >
                      {t.status === "closed"
                        ? "已关闭"
                        : t.status === "answered"
                          ? "处理中 · 已回复"
                          : "处理中 · 待回复"}
                    </span>
                  </td>
                  <td>{stamp(t.updated_at)}</td>
                  <td>
                    <button className="text-button" onClick={() => S(t.id)}>
                      查看
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {!data.data?.items.length && (
          <div className="empty">
            <Ticket />
            暂无
            {filter === "processing"
              ? "处理中的"
              : filter === "closed"
                ? "已关闭的"
                : ""}
            工单
          </div>
        )}
        <ListPager
          page={data.data?.page ?? page}
          total={data.data?.total ?? 0}
          change={P}
          size={size}
          onSize={(n) => {
            setPageSize(n);
            P(1);
          }}
        />
      </section>
      {id !== null && (
        <Modal title={id ? "工单 #" + id : "新建工单"} close={closeModal}>
          <Message text={err} />
          {!!id && !detail && <p className="muted">正在加载对话…</p>}
          {detail && (
            <>
              <div className="ticket-detail-heading">
                <h3>{detail.ticket.subject}</h3>
                <span
                  className={
                    "badge " + (detail.ticket.priority === 2 ? "red" : "blue")
                  }
                >
                  {priorityName[detail.ticket.priority]}优先级
                </span>
              </div>
              {detail.withdrawal && (
                <WithdrawalReview
                  w={detail.withdrawal}
                  admin={admin}
                  done={async () => {
                    D(await api("/tickets/" + id));
                    data.refresh();
                  }}
                />
              )}
              <div
                className="ticket-thread"
                ref={thread}
                onScroll={(e) => {
                  const el = e.currentTarget;
                  follow.current =
                    el.scrollHeight - el.scrollTop - el.clientHeight < 80;
                }}
                role="log"
                aria-label="工单对话"
                aria-live="polite"
              >
                {(more ?? detail.has_earlier) && (
                  <button
                    type="button"
                    className="text-button"
                    disabled={loadingEarlier}
                    onClick={() => void loadEarlier()}
                  >
                    加载更早消息
                  </button>
                )}
                {messages.map((m: Row) => (
                  <article
                    className={
                      "ticket-message " +
                      (m.user_id === detail.viewer_id ? "own" : "peer")
                    }
                    key={m.id}
                  >
                    <small>
                      {m.user_id === detail.viewer_id ? "我" : m.name} ·{" "}
                      {m.role === "admin"
                        ? "管理员"
                        : m.role === "support"
                          ? "客服"
                          : "用户"}
                      <time>{stamp(m.created_at)}</time>
                    </small>
                    <p>{m.body}</p>
                  </article>
                ))}
              </div>
              {detail.ticket.status === "closed" && (
                <div className="ticket-closed">
                  此工单已关闭{!admin ? "，如需进一步帮助，请新建工单。" : "。"}
                </div>
              )}
            </>
          )}
          {(!id || (detail && detail.ticket.status !== "closed")) && (
            <form
              className="stack-form"
              onSubmit={(e) => {
                e.preventDefault();
                void reply();
              }}
            >
              {id === 0 && (
                <>
                  <Field label="工单主题">
                    <input
                      required
                      maxLength={120}
                      value={subject}
                      onChange={(e) => T(e.target.value)}
                    />
                  </Field>
                  <Field label="优先级">
                    <select
                      value={priority}
                      onChange={(e) => Q(Number(e.target.value))}
                    >
                      <option value="0">低 · 一般咨询</option>
                      <option value="1">普通 · 需要协助</option>
                      <option value="2">高 · 服务无法使用</option>
                    </select>
                  </Field>
                </>
              )}
              <Field label="工单内容">
                <textarea
                  required
                  maxLength={8000}
                  rows={4}
                  value={body}
                  onChange={(e) => V(e.target.value)}
                />
              </Field>
              <div className="row-actions">
                <button className="primary" disabled={busy}>
                  发送{id ? "回复" : "工单"}
                </button>
                {!!id && (
                  <button
                    type="button"
                    className="secondary"
                    disabled={busy}
                    onClick={() => void reply(true)}
                  >
                    关闭工单
                  </button>
                )}
              </div>
            </form>
          )}
        </Modal>
      )}
    </>
  );
}
export function DocumentsPage({ admin = false }: { admin?: boolean }) {
  const api = useContext(Context),
    data = useData<Row>("/documents"),
    [edit, S] = useState<Row | null>(null),
    [view, V] = useState<Row | null>(null),
    [err, E] = useState(""),
    [busy, B] = useState(false);
  async function openDocument(id: number, editing: boolean) {
    B(true);
    E("");
    try {
      const detail = await api<Row>("/documents/" + id);
      if (editing) S(detail);
      else V(detail);
    } catch (e) {
      E((e as Error).message);
    } finally {
      B(false);
    }
  }
  return (
    <>
      <Heading title={admin ? "使用文档管理" : "使用文档"}>
        {admin && (
          <button
            className="primary"
            onClick={() =>
              S({ id: 0, title: "", body: "", published: false, sort_order: 0 })
            }
          >
            <Plus size={16} />
            新增文档
          </button>
        )}
      </Heading>
      <Message text={err || data.error} />
      <div className="document-list">
        {data.data?.items.map((d: Row) => (
          <section className="card document-row" key={d.id}>
            {admin ? (
              <>
                <h2 className="document-title">
                  <BookOpen size={19} />
                  <span>{d.title}</span>
                </h2>
                <button
                  className="text-button"
                  disabled={busy}
                  onClick={() => void openDocument(d.id, true)}
                >
                  编辑{!d.published ? " · 草稿" : ""}
                </button>
              </>
            ) : (
              <button
                className="document-open"
                disabled={busy}
                onClick={() => void openDocument(d.id, false)}
              >
                <BookOpen size={19} />
                <span>{d.title}</span>
                <ChevronRight size={18} />
              </button>
            )}
          </section>
        ))}
      </div>
      {view && (
        <Modal title={view.title} close={() => V(null)}>
          <RichText className="document-body" source={view.body} />
        </Modal>
      )}
      {edit && (
        <Modal title="编辑使用文档" close={() => S(null)}>
          <form
            className="stack-form"
            onSubmit={async (e) => {
              e.preventDefault();
              B(true);
              E("");
              try {
                const { title, body, published, sort_order } = edit;
                await api("/admin/documents/" + edit.id, "PUT", {
                  title,
                  body,
                  published,
                  sort_order,
                });
                S(null);
                data.refresh();
              } catch (e) {
                E((e as Error).message);
              } finally {
                B(false);
              }
            }}
          >
            <Message text={err} />
            <Field label="文档标题">
              <input
                required
                value={edit.title}
                maxLength={120}
                onChange={(e) => S({ ...edit, title: e.target.value })}
              />
            </Field>
            <Field label="文档正文" hint="支持 Markdown 和 HTML 排版。">
              <textarea
                required
                rows={14}
                value={edit.body}
                maxLength={60000}
                onChange={(e) => S({ ...edit, body: e.target.value })}
              />
            </Field>
            <RichTextPreview label="预览正文" source={edit.body} />
            <Field label="显示顺序">
              <input
                type="number"
                value={edit.sort_order}
                onChange={(e) => S({ ...edit, sort_order: +e.target.value })}
              />
            </Field>
            <Toggle
              label="发布给用户"
              checked={edit.published}
              onChange={(v) => S({ ...edit, published: v })}
            />
            <button className="primary" disabled={busy}>
              保存文档
            </button>
          </form>
        </Modal>
      )}
    </>
  );
}
export function PaymentsPage() {
  const api = useContext(Context),
    data = useData<Row>("/payment-methods"),
    [f, S] = useState<Row | null>(null),
    [err, E] = useState(""),
    [busy, B] = useState(false);
  return (
    <>
      <Heading title="支付配置" sub="支付宝和微信需分别添加支付方式。">
        <button
          className="primary"
          onClick={() =>
            S({
              id: 0,
              name: "支付宝",
              type: "alipay",
              gateway: "",
              callback_domain: "",
              pid: "",
              secret: "",
              enabled: true,
              version: 0,
              fee_percent: "",
            })
          }
        >
          <Plus size={16} />
          添加支付方式
        </button>
      </Heading>
      <Message text={err || data.error} />
      <div className="plan-grid">
        {data.data?.items.map((m: Row) => (
          <section className="card" key={m.id}>
            <div className="card-heading">
              <h2>{m.name}</h2>
              <span className={"badge " + (m.enabled ? "green" : "red")}>
                {m.enabled ? "已启用" : "已停用"}
              </span>
            </div>
            <p>易支付 · {m.type === "alipay" ? "支付宝" : "微信支付"}</p>
            <p>商户 ID：{m.pid}</p>
            <p>支付手续费：{(m.fee_bps || 0) / 100}%</p>
            <p className="mono wrap">{m.gateway}</p>
            {m.callback_domain && (
              <p className="mono wrap">
                回调入口：{m.callback_domain}/payment/notify
              </p>
            )}
            <button
              className="secondary"
              onClick={() =>
                S({
                  ...m,
                  secret: "",
                  fee_percent: String((m.fee_bps || 0) / 100),
                })
              }
            >
              配置支付方式
            </button>
          </section>
        ))}
      </div>
      <section className="card help-note">
        <h3>配置说明</h3>
        <p>
          接口填写商户后台提供的 HTTPS 网关或 submit.php 地址。支付宝对应
          alipay，微信对应
          wxpay。取消或超时后余额锁定自动退回；超时后到账的款项转入用户余额，不会重复开通套餐。
        </p>
        <p>
          支付网关通过 /payment/notify
          通知本站到账。回调域名留空时使用站点主域名。
        </p>
      </section>
      {f && (
        <Modal title="易支付配置" close={() => S(null)}>
          <form
            className="stack-form"
            onSubmit={async (e) => {
              e.preventDefault();
              B(true);
              E("");
              try {
                const { name, type, gateway, pid, secret, enabled, version } =
                  f;
                const fee = Number(f.fee_percent || 0);
                if (
                  !Number.isFinite(fee) ||
                  fee < 0 ||
                  fee > 100 ||
                  Math.abs(fee * 100 - Math.round(fee * 100)) > 0.000001
                )
                  throw Error("手续费需为 0–100%，最多两位小数");
                await api("/admin/payment-methods/" + f.id, "PUT", {
                  name,
                  type,
                  gateway,
                  callback_domain: f.callback_domain ?? "",
                  pid,
                  secret,
                  enabled,
                  version,
                  fee_bps: Math.round(fee * 100),
                });
                S(null);
                data.refresh();
              } catch (e) {
                E((e as Error).message);
              } finally {
                B(false);
              }
            }}
          >
            <Message text={err} />
            <Field label="支付方式名称">
              <input
                required
                value={f.name}
                onChange={(e) => S({ ...f, name: e.target.value })}
              />
            </Field>
            <Field label="支付类型">
              <select
                value={f.type}
                onChange={(e) =>
                  S({
                    ...f,
                    type: e.target.value,
                    name: e.target.value === "alipay" ? "支付宝" : "微信支付",
                  })
                }
              >
                <option value="alipay">支付宝（alipay）</option>
                <option value="wxpay">微信支付（wxpay）</option>
              </select>
            </Field>
            <Field label="支付接口地址">
              <input
                required
                type="url"
                placeholder="https://商户接口域名/submit.php"
                value={f.gateway}
                onChange={(e) => S({ ...f, gateway: e.target.value })}
              />
            </Field>
            <Field
              label="支付回调域名"
              hint="可选。域名需通过 HTTPS 将 /payment/notify 转发到本面板。"
            >
              <input
                inputMode="url"
                placeholder="pay.example.com"
                value={f.callback_domain ?? ""}
                onChange={(e) => S({ ...f, callback_domain: e.target.value })}
              />
            </Field>
            <Field label="商户 ID">
              <input
                required
                inputMode="numeric"
                value={f.pid}
                onChange={(e) => S({ ...f, pid: e.target.value })}
              />
            </Field>
            <Field label="商户密钥" hint={f.id ? "留空保留原密钥" : ""}>
              <input
                type="password"
                autoComplete="new-password"
                required={!f.id}
                value={f.secret}
                onChange={(e) => S({ ...f, secret: e.target.value })}
              />
            </Field>
            <Field
              label="支付手续费（%）"
              hint="留空为 0。按优惠及折抵后的套餐金额、余额抵扣前计算，四舍五入到分；纯余额支付及余额充值不收取。"
            >
              <input
                type="number"
                min="0"
                max="100"
                step="0.01"
                placeholder="0"
                value={f.fee_percent ?? String((f.fee_bps || 0) / 100)}
                onChange={(e) => S({ ...f, fee_percent: e.target.value })}
              />
            </Field>
            <Toggle
              label="启用此支付方式"
              checked={f.enabled}
              onChange={(v) => S({ ...f, enabled: v })}
            />
            <button className="primary" disabled={busy}>
              保存支付配置
            </button>
          </form>
        </Modal>
      )}
    </>
  );
}
export function CouponsPage() {
  const api = useContext(Context),
    data = useData<Row>("/admin/coupons"),
    plans = useData<Row>("/admin/plans"),
    [f, S] = useState<Row | null>(null),
    [err, E] = useState(""),
    [busy, B] = useState(false);
  return (
    <>
      <Heading
        title="优惠券管理"
        sub="每单限一张优惠券；已有长期优惠的续费订单不支持填写其他优惠券。"
      >
        <button
          className="primary"
          onClick={() =>
            S({
              id: 0,
              code: "",
              name: "",
              kind: "first_month",
              discount_bps: 1000,
              plan_ids: [],
              cycles: [],
              max_uses: 100,
              per_user: 1,
              starts_at: new Date().toISOString(),
              expires_at: new Date(Date.now() + 30 * 86400000).toISOString(),
              enabled: true,
            })
          }
        >
          <Plus size={16} />
          创建优惠券
        </button>
      </Heading>
      <Message text={err || data.error} />
      <section className="card">
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>优惠码 / 名称</th>
                <th>类型</th>
                <th>减免</th>
                <th>已用 / 上限</th>
                <th>有效期至</th>
                <th>状态</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {data.data?.items.map((c: Row) => (
                <tr key={c.id}>
                  <td>
                    <b>{c.code}</b>
                    <small>{c.name}</small>
                  </td>
                  <td>
                    {c.kind === "first_month"
                      ? "首月优惠"
                      : c.kind === "renewal"
                        ? "续费优惠 · 本单"
                        : c.kind === "renewal_recurring"
                          ? "续费优惠 · 长期"
                          : "长期优惠"}
                    <small>
                      {c.cycles?.length
                        ? c.cycles.map((k: string) => cycles[k]).join("、")
                        : "全部适用周期"}
                    </small>
                  </td>
                  <td>{c.discount_bps / 100}%</td>
                  <td>
                    {c.used} / {c.max_uses}
                  </td>
                  <td>{stamp(c.expires_at)}</td>
                  <td>{c.enabled ? "启用" : "停用"}</td>
                  <td>
                    <button className="text-button" onClick={() => S(c)}>
                      设置
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
      {f && (
        <Modal title="优惠券设置" close={() => S(null)}>
          <form
            className="stack-form"
            onSubmit={async (e) => {
              e.preventDefault();
              B(true);
              E("");
              try {
                const { id, used, ...body } = f;
                await api("/admin/coupons/" + id, "PUT", body);
                S(null);
                data.refresh();
              } catch (e) {
                E((e as Error).message);
              } finally {
                B(false);
              }
            }}
          >
            <Message text={err} />
            <div className="form-columns">
              <Field label="优惠码">
                <input
                  required
                  pattern="[a-zA-Z0-9-]{3,64}"
                  value={f.code}
                  onChange={(e) =>
                    S({ ...f, code: e.target.value.toUpperCase() })
                  }
                />
              </Field>
              <Field label="优惠券名称">
                <input
                  required
                  value={f.name}
                  onChange={(e) => S({ ...f, name: e.target.value })}
                />
              </Field>
            </div>
            <Field label="优惠券类型">
              <select
                value={f.kind}
                onChange={(e) => S({ ...f, kind: e.target.value })}
              >
                <option value="first_month">首月优惠（首次购买）</option>
                <option value="recurring">
                  长期优惠（绑定套餐后续费沿用）
                </option>
                <option value="renewal">续费优惠（仅本单）</option>
                <option value="renewal_recurring">续费优惠（长期）</option>
              </select>
            </Field>
            <Field
              label="减免比例（%）"
              hint="例如填写 20 表示减免 20%，即八折。首月券按周期价格除以月数计算首月金额。"
            >
              <input
                required
                type="number"
                min="0.01"
                max="100"
                step="0.01"
                value={f.discount_bps / 100}
                onChange={(e) =>
                  S({ ...f, discount_bps: Math.round(+e.target.value * 100) })
                }
              />
            </Field>
            <div className="form-columns">
              <Field label="总使用次数">
                <input
                  type="number"
                  min="1"
                  max="1000000"
                  required
                  value={f.max_uses}
                  onChange={(e) => S({ ...f, max_uses: +e.target.value })}
                />
              </Field>
              <Field label="每位用户可绑定次数">
                <input
                  type="number"
                  min="1"
                  max="10000"
                  required
                  value={f.per_user}
                  onChange={(e) => S({ ...f, per_user: +e.target.value })}
                />
              </Field>
            </div>
            {[
              ["starts_at", "开始时间"],
              ["expires_at", "结束时间"],
            ].map(([k, t]) => (
              <Field label={t} key={k}>
                <input
                  type="datetime-local"
                  required
                  value={localTime(f[k])}
                  onChange={(e) => {
                    if (e.target.value)
                      S({ ...f, [k]: fromLocalTime(e.target.value) });
                  }}
                />
              </Field>
            ))}
            <fieldset className="plan-bindings">
              <legend>适用套餐（不选表示全部）</legend>
              {plans.data?.items.map((p: Row) => (
                <label key={p.id}>
                  <input
                    type="checkbox"
                    checked={f.plan_ids.includes(p.id)}
                    onChange={(e) =>
                      S({
                        ...f,
                        plan_ids: e.target.checked
                          ? [...f.plan_ids, p.id]
                          : f.plan_ids.filter((id: number) => id !== p.id),
                      })
                    }
                  />
                  {p.name}
                </label>
              ))}
            </fieldset>
            <fieldset className="plan-bindings">
              <legend>适用周期（不选表示全部适用周期）</legend>
              {Object.entries(cycles)
                .filter(([key]) => key !== "reset")
                .map(([key, label]) => {
                  const checked = f.cycles.includes(key);
                  const offered =
                    !f.plan_ids.length ||
                    plans.data?.items.some(
                      (p: Row) =>
                        f.plan_ids.includes(p.id) && p.prices?.[key] != null,
                    );
                  return (
                    <label key={key}>
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={
                          !checked &&
                          (!offered ||
                            (key === "one_time" && f.kind !== "recurring"))
                        }
                        onChange={(e) =>
                          S({
                            ...f,
                            cycles: e.target.checked
                              ? [...f.cycles, key]
                              : f.cycles.filter((c: string) => c !== key),
                          })
                        }
                      />
                      {label}
                    </label>
                  );
                })}
              <small>
                套餐和周期须同时匹配。一次性购买可用长期优惠，仅抵扣本单。
              </small>
            </fieldset>
            <Toggle
              label="启用优惠券"
              checked={f.enabled}
              onChange={(v) => S({ ...f, enabled: v })}
            />
            <button className="primary" disabled={busy}>
              保存优惠券
            </button>
          </form>
        </Modal>
      )}
    </>
  );
}
export function AccessRulesPage() {
  const api = useContext(Context),
    data = useData<Row>("/admin/access-rules"),
    nodes = useData<Row>("/admin/nodes"),
    [f, S] = useState<Row | null>(null),
    [values, V] = useState(""),
    [err, E] = useState(""),
    [busy, B] = useState(false);
  function edit(f: Row) {
    S(f);
    V(f.values.join("\n"));
  }
  return (
    <>
      <Heading
        title="审计与访问规则"
        sub="规则按节点内核下发，支持 sing-box 与 Xray。"
      >
        <button
          className="primary"
          onClick={() =>
            edit({
              id: 0,
              name: "",
              kind: "domain_suffix",
              values: [],
              node_ids: [],
              enabled: true,
            })
          }
        >
          <Plus size={16} />
          添加规则
        </button>
      </Heading>
      <Message text={err || data.error} />
      <div className="toolbar">
        <button
          className="secondary"
          onClick={() =>
            edit({
              id: 0,
              name: "屏蔽 SSH 目标端口",
              kind: "port",
              values: ["22"],
              node_ids: [],
              enabled: true,
            })
          }
        >
          屏蔽端口 22
        </button>
        <button
          className="secondary"
          onClick={() =>
            edit({
              id: 0,
              name: "屏蔽常见测速域名",
              kind: "domain_suffix",
              values: ["speedtest.net", "fast.com", "speed.cloudflare.com"],
              node_ids: [],
              enabled: true,
            })
          }
        >
          常见测速域名
        </button>
      </div>
      <section className="card help-note">
        <p>
          域名正则用于匹配目标域名，内容正则用于检测解码后连接前 16 KiB
          的明文特征（例如 BitTorrent
          protocol）。每行一条，保留大小写与反斜杠；不支持回溯引用。内容规则无法解密
          HTTPS 内容，匹配完成前已经转发的前缀不能撤回。
        </p>
      </section>
      <section className="card">
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>名称</th>
                <th>类型</th>
                <th>匹配项</th>
                <th>生效节点</th>
                <th>状态</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {data.data?.items.map((r: Row) => (
                <tr key={r.id}>
                  <td>{r.name}</td>
                  <td>
                    {
                      {
                        domain: "完整域名",
                        domain_suffix: "域名后缀",
                        port: "端口",
                        domain_regex: "域名正则",
                        payload_regex: "内容正则",
                      }[r.kind as string]
                    }
                  </td>
                  <td className="wrap">{r.values.join(", ")}</td>
                  <td>
                    {r.node_ids.length
                      ? r.node_ids.length + " 个节点"
                      : "全部节点"}
                  </td>
                  <td>{r.enabled ? "启用" : "停用"}</td>
                  <td>
                    <div className="row-actions">
                      <button className="text-button" onClick={() => edit(r)}>
                        编辑
                      </button>
                      <button
                        className="text-button danger-text"
                        onClick={async () => {
                          if (
                            !confirm(
                              "删除此规则后对应访问限制会解除。确定删除？",
                            )
                          )
                            return;
                          try {
                            await api("/admin/access-rules/" + r.id, "DELETE");
                            data.refresh();
                          } catch (e) {
                            E((e as Error).message);
                          }
                        }}
                      >
                        删除
                      </button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
      {f && (
        <Modal title="配置访问规则" close={() => S(null)}>
          <form
            className="stack-form"
            onSubmit={async (e) => {
              e.preventDefault();
              B(true);
              E("");
              try {
                const { id, ...body } = f;
                await api("/admin/access-rules/" + id, "PUT", {
                  ...body,
                  values: values
                    .split(/\n/)
                    .map((v) => v.trim())
                    .filter(Boolean),
                });
                S(null);
                data.refresh();
              } catch (e) {
                E((e as Error).message);
              } finally {
                B(false);
              }
            }}
          >
            <Message text={err} />
            <Field label="规则名称">
              <input
                required
                value={f.name}
                onChange={(e) => S({ ...f, name: e.target.value })}
              />
            </Field>
            <Field label="匹配类型">
              <select
                value={f.kind}
                onChange={(e) => S({ ...f, kind: e.target.value })}
              >
                <option value="domain_suffix">域名后缀（含子域名）</option>
                <option value="domain">完整域名</option>
                <option value="port">目标端口</option>
                <option value="domain_regex">域名正则表达式</option>
                <option value="payload_regex">
                  内容正则表达式（前 16 KiB）
                </option>
              </select>
            </Field>
            <Field label="匹配值（每行一个）">
              <textarea
                required
                rows={7}
                value={values}
                onChange={(e) => V(e.target.value)}
                placeholder={f.kind === "port" ? "22\n25" : "example.com"}
              />
            </Field>
            <fieldset className="plan-bindings">
              <legend>生效节点（不选表示全部）</legend>
              {nodes.data?.items.map((n: Row) => (
                <label key={n.id}>
                  <input
                    type="checkbox"
                    checked={f.node_ids.includes(n.id)}
                    onChange={(e) =>
                      S({
                        ...f,
                        node_ids: e.target.checked
                          ? [...f.node_ids, n.id]
                          : f.node_ids.filter((id: number) => id !== n.id),
                      })
                    }
                  />
                  {n.name}
                </label>
              ))}
            </fieldset>
            <Toggle
              label="启用规则"
              checked={f.enabled}
              onChange={(v) => S({ ...f, enabled: v })}
            />
            <button className="primary" disabled={busy}>
              保存并下发规则
            </button>
          </form>
        </Modal>
      )}
    </>
  );
}
export function MailTemplates() {
  const api = useContext(Context),
    data = useData<Row>("/admin/mail-templates"),
    [f, S] = useState<Row | null>(null),
    [err, E] = useState(""),
    [ok, O] = useState(""),
    [busy, B] = useState(false),
    [preview, Preview] = useState<Row | null>(null);
  const labels: Record<string, string> = {
    verification: "邮箱验证码",
    password_reset: "找回密码验证码",
    email_login: "邮箱登录验证码",
    telegram_unlink: "Telegram 解绑验证码",
    notice: "站点通知",
    expiry: "到期提醒",
    traffic: "流量提醒",
    login: "登录提醒",
    ticket_reply: "工单回复通知",
    auto_renew_success: "自动续费成功",
    auto_renew_attention: "自动续费异常提醒",
  };
  return (
    <>
      <Heading
        title="邮件模板"
        sub="到期前 3 天、流量达 80% 或工单收到管理员回复时自动提醒。"
      />
      <Message text={err || data.error} />
      <Message text={ok} good />
      <div className="plan-grid">
        {data.data?.items.map((m: Row) => (
          <section className="card" key={m.kind}>
            <div className="card-heading">
              <h3>
                <Mail size={18} /> {labels[m.kind]}
              </h3>
              <span className={"badge " + (m.enabled ? "green" : "red")}>
                {m.enabled ? "启用" : "停用"}
              </span>
            </div>
            <p>{m.subject}</p>
            <button
              className="secondary"
              onClick={() => {
                S(m);
                Preview(null);
                E("");
              }}
            >
              编辑模板
            </button>
          </section>
        ))}
      </div>
      <MailNotice plans={data.data?.notice_plans} refresh={data.refresh} />
      <section className="card">
        <h3>最近投递记录</h3>
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>收件人</th>
                <th>主题</th>
                <th>状态</th>
                <th>尝试次数</th>
                <th>创建时间</th>
              </tr>
            </thead>
            <tbody>
              {data.data?.jobs.map((j: Row) => (
                <tr key={j.id}>
                  <td>{j.recipient}</td>
                  <td>{j.subject}</td>
                  <td>
                    {
                      {
                        pending: "待发送",
                        sending: "发送中",
                        sent: "SMTP 已接受",
                        failed: "投递失败",
                      }[j.status as string]
                    }
                  </td>
                  <td>
                    {j.attempts}
                    {j.last_error && <small>{j.last_error}</small>}
                    {j.status === "failed" && (
                      <button
                        className="text-button"
                        disabled={busy}
                        onClick={async () => {
                          if (
                            !window.confirm(
                              "上次邮件可能已被邮局接受。确认核对收件情况后重新投递？",
                            )
                          )
                            return;
                          B(true);
                          E("");
                          try {
                            await api(
                              `/admin/mail-jobs/${j.id}/retry`,
                              "POST",
                              {},
                            );
                            data.refresh();
                          } catch (e) {
                            E((e as Error).message);
                          } finally {
                            B(false);
                          }
                        }}
                      >
                        重新投递
                      </button>
                    )}
                  </td>
                  <td>{stamp(j.created_at)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
      {f && (
        <Modal title={labels[f.kind] + "模板"} close={() => S(null)}>
          <form
            className="stack-form"
            onSubmit={async (e) => {
              e.preventDefault();
              B(true);
              E("");
              try {
                await api("/admin/mail-templates/" + f.kind, "PUT", {
                  subject: f.subject,
                  body: f.body,
                  enabled: f.enabled,
                });
                S(null);
                data.refresh();
              } catch (e) {
                E((e as Error).message);
              } finally {
                B(false);
              }
            }}
          >
            <Message text={err} />
            <Field label="邮件主题">
              <input
                required
                maxLength={200}
                value={f.subject}
                onChange={(e) => S({ ...f, subject: e.target.value })}
              />
            </Field>
            <Field label="邮件正文">
              <textarea
                required
                rows={10}
                maxLength={16000}
                value={f.body.replaceAll("\\n", "\n")}
                onChange={(e) => S({ ...f, body: e.target.value })}
              />
            </Field>
            <p className="muted">
              变量：
              {
                "{{site}} {{url}} {{name}} {{code}} {{purpose}} {{message}} {{plan}} {{expires}} {{time}} {{ip}} {{ticket_id}} {{ticket_subject}} {{reply}} {{cycle}} {{amount}} {{balance}} {{order}}"
              }
              。验证码必须保留 {"{{code}}"}。
            </p>
            {![
              "verification",
              "password_reset",
              "email_login",
              "telegram_unlink",
            ].includes(f.kind) && (
              <Toggle
                label="启用此邮件"
                checked={f.enabled}
                onChange={(v) => S({ ...f, enabled: v })}
              />
            )}
            <div className="row-actions">
              <button className="primary" disabled={busy}>
                保存邮件模板
              </button>
              <button
                type="button"
                className="secondary"
                disabled={busy}
                onClick={async () => {
                  B(true);
                  E("");
                  try {
                    Preview(
                      await api<Row>(
                        "/admin/mail-templates/" + f.kind + "/preview",
                        "POST",
                        {
                          subject: f.subject,
                          body: f.body,
                          enabled: f.enabled,
                        },
                      ),
                    );
                  } catch (e) {
                    E((e as Error).message);
                  } finally {
                    B(false);
                  }
                }}
              >
                预览邮件
              </button>
            </div>
            {preview && (
              <div className="mail-preview">
                <p className="muted">
                  示例数据预览，不会发送邮件。修改后请重新预览。
                </p>
                <article className="mail-preview-paper" aria-label="邮件预览">
                  <small>{labels[f.kind]}</small>
                  <h2>{preview.subject}</h2>
                  <div>
                    {preview.text.split("\n").map((line: string, i: number) => (
                      <p
                        key={i}
                        className={
                          [
                            "verification",
                            "password_reset",
                            "email_login",
                          ].includes(f.kind) && line === "268915"
                            ? "mail-preview-code"
                            : ""
                        }
                      >
                        {line || "\u00a0"}
                      </p>
                    ))}
                  </div>
                  <span className="mail-preview-action">
                    {f.kind === "ticket_reply" ? "查看工单" : "前往站点"} →
                  </span>
                  <footer>这是一封系统邮件，请通过站点工单联系我们。</footer>
                </article>
              </div>
            )}
          </form>
        </Modal>
      )}
    </>
  );
}
export function SubscriptionTemplates() {
  const templates = [
    [
      "Xray JSON",
      "xray",
      "VMess / VLESS / Trojan 的兼容配置",
      "XHTTP · mKCP · VLESS Encryption",
      "原生配置保留扩展参数；直接运行默认使用第一个出站。",
    ],
    [
      "Sing-box",
      "sing-box",
      "自动包含该客户端支持的节点协议",
      "mixed 本机入口 · selector / urltest · 现代 DNS 与路由规则",
      "自签证书随配置携带并校验。",
    ],
    [
      "Clash（Meta 内核）",
      "clash",
      "自动包含该客户端支持的节点协议",
      "PROXY 选择 · AUTO 测速 · FALLBACK 故障切换",
      "保留旧链接；普通 Clash 内核不支持当前所有协议。",
    ],
    [
      "Clash Meta / Mihomo",
      "clashmeta",
      "自动包含该客户端支持的节点协议",
      "适用于 Clash Verge Rev、Clash Meta for Android 和 Mihomo",
      "自签证书使用 SHA-256 指纹验证。",
    ],
    [
      "Stash",
      "stash",
      "自动包含该客户端支持的节点协议",
      "节点选择 · 自动测速 · 故障切换",
      "使用 Stash 证书指纹字段，自动排除 SS2022 ChaCha 节点。",
    ],
    [
      "Surge",
      "surge",
      "自动包含该客户端支持的节点协议",
      "INI 配置 · 托管订阅更新 · 自动选择与故障切换",
      "保留证书指纹，不开放远程控制器；自动排除 SS2022 ChaCha 节点。",
    ],
    [
      "Egern",
      "egern",
      "Shadowsocks / AnyTLS",
      "原生 YAML · 节点选择与自动测速",
      "SS 支持原生 TCP 与 HTTP 伪装；不将 WS 或真正 TLS 转换为 simple-obfs。",
    ],
    [
      "Surfboard",
      "surfboard",
      "自动包含该客户端支持的节点协议",
      "INI 配置 · 托管订阅更新 · 自动选择与故障切换",
      "使用兼容的代理字段；自动排除 SS2022 ChaCha 节点。",
    ],
  ];
  return (
    <>
      <Heading title="订阅模板" />
      <section className="card">
        <h2>通用 Base64</h2>
        <p>自签证书节点请使用专用模板保留证书信任配置。</p>
      </section>
      <div className="maintenance-grid">
        {templates.map(([name, format, protocols, groups, note]) => (
          <section className="card" key={format}>
            <div className="card-heading">
              <h2>{name}</h2>
              <span className="badge blue">{format}</span>
            </div>
            <p>{protocols}</p>
            <p className="muted">{groups}</p>
            <hr />
            <p>{note}</p>
          </section>
        ))}
      </div>
      <section className="card">
        <h3>分流与授权</h3>
        <p>
          局域网、中国大陆域名和 IP 直连，其他流量走所选节点。支持远程规则的模板每天检查更新。Xray 系列使用客户端的 Geo 数据文件，通用 Base64 的分流由客户端设置。
        </p>
        <p>是否允许不安全连接遵循节点设置。</p>
      </section>
    </>
  );
}
