import {
  BookOpen,
  ChevronRight,
  Copy,
  Download,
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
} from "./network";
import { usePageSize } from "./pagination";
import { WithdrawalReview } from "./wallet";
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
const cycles: Record<string, string> = {
  monthly: "月付",
  quarterly: "季付",
  half_yearly: "半年付",
  yearly: "年付",
  one_time: "一次性",
  reset: "重置流量",
};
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
export function TrafficPage() {
  const [month, M] = useState(
      new Date()
        .toLocaleDateString("en-CA", { timeZone: "Asia/Hong_Kong" })
        .slice(0, 7),
    ),
    data = useData<Row>("/traffic" + "?month=" + month, true);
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
                {cycle === "one_time"
                  ? "已应用本单优惠。"
                  : ["recurring", "renewal_recurring"].includes(
                        quote.coupon_kind,
                      )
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
export function SubscriptionClients({
  url,
  doh,
}: {
  url: string;
  doh?: { enabled: boolean; status?: string; url?: string };
}) {
  const [message, M] = useState("");
  const items = [
    ["base64", "通用 Base64", "base64"],
    ["clash", "Clash（Meta 内核）", "clash"],
    ["mihomo", "Clash Meta / Mihomo", "clashmeta"],
    ["clash-verge", "Clash Verge Rev", "clash"],
    ["clash-meta-android", "Clash Meta for Android", "clash"],
    ["sing-box", "sing-box", "sing-box"],
    ["v2rayng", "v2rayNG", "v2rayng"],
    ["v2rayn", "v2rayN（Windows）", "v2rayn"],
    ["xray", "Xray JSON", "xray"],
    ["stash", "Stash", "stash"],
    ["surge", "Surge", "surge"],
    ["egern", "Egern", "egern"],
    ["surfboard", "Surfboard", "surfboard"],
  ];
  return (
    <section className="client-subscriptions" aria-label="客户端订阅">
      <h3>客户端订阅</h3>
      {doh?.enabled && (
        <div className="private-doh-subscription">
          {doh.url ? (
            <>
              <div className="client-subscription-row">
                <Field label="专属私有 DoH 地址">
                  <input
                    readOnly
                    value={doh.url}
                    onFocus={(e) => e.currentTarget.select()}
                  />
                </Field>
                <div className="client-subscription-actions">
                  <button
                    className="secondary"
                    aria-label="复制私有 DoH 地址"
                    onClick={async () => {
                      try {
                        await navigator.clipboard.writeText(doh.url!);
                        M("已复制私有 DoH 地址");
                      } catch {
                        M("请选中输入框内容复制");
                      }
                    }}
                  >
                    <Copy size={16} />
                    复制
                  </button>
                </div>
              </div>
              <p className="muted">
                完整配置订阅已包含此地址。普通 Base64 节点订阅无法携带 DNS
                设置，需在客户端单独设置。
              </p>
            </>
          ) : (
            <p role="status">
              {doh.status === "inactive"
                ? "套餐授权不可用，私有 DoH 已进入暂停处理。"
                : "私有 DoH 正在同步，完成后会自动显示地址。"}
            </p>
          )}
          <hr />
        </div>
      )}

      {items.map(([id, name, format]) => {
        const link = url + "?format=" + format;
        return (
          <div className="client-subscription-row" key={id}>
            <Field label={name + " 订阅链接"}>
              <input
                readOnly
                value={link}
                onFocus={(e) => e.currentTarget.select()}
              />
            </Field>
            <div className="client-subscription-actions">
              <button
                className="secondary"
                aria-label={"复制 " + name + " 订阅链接"}
                onClick={async () => {
                  try {
                    await navigator.clipboard.writeText(link);
                    M("已复制 " + name + " 订阅链接");
                  } catch {
                    M("请选中输入框内容复制");
                  }
                }}
              >
                <Copy size={16} />
                复制
              </button>
              <a
                className="secondary"
                href={link}
                download
                aria-label={"下载 " + name + " 配置"}
              >
                <Download size={16} />
                下载
              </a>
            </div>
          </div>
        );
      })}
      <Message text={message} good />
    </section>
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
export function TicketsPage({ support = false }: { support?: boolean } = {}) {
  const admin = support;
  const endpoint = support ? "/support/tickets" : "/tickets";
  const [size, setPageSize] = usePageSize("tickets");
  const api = useContext(Context),
    [filter, F] = useState(admin ? "processing" : "all"),
    [page, P] = useState(1),
    data = useData<Row>(
      `${endpoint}?status=${filter}&page=${page}&page_size=${size}&scope=${admin ? "all" : "mine"}`,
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
        const r = await api<Row>(endpoint + "/" + id);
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
  }, [id, api, endpoint]);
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
      const r = await api<Row>(`${endpoint}/${id}?before=${messages[0].id}`);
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
      const r = await api<Row>(endpoint + "/" + id, "POST", {
        ...(support ? {} : { subject, priority }),
        body,
        close,
      });
      follow.current = true;
      V("");
      T("");
      if (id !== r.id) S(r.id);
      else D(await api(endpoint + "/" + r.id));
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
                    D(await api(endpoint + "/" + id));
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
export function DocumentsPage() {
  const admin = false;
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
          <div className="document-body">
            {view.body.replaceAll("\\n", "\n")}
          </div>
        </Modal>
      )}
    </>
  );
}
