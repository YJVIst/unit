import { useContext, useEffect, useState } from "react";
import { RefreshCw } from "lucide-react";
import { Context, Field, Message, Toggle, useData, stamp } from "./network";

type Row = Record<string, any>;
const cycles: Record<string, string> = {
  monthly: "月付",
  quarterly: "季付",
  half_yearly: "半年付",
  yearly: "年付",
};
const money = (n: number) => "¥" + (n / 100).toFixed(2);
export function AutoRenewal() {
  const api = useContext(Context),
    data = useData<Row>("/auto-renewal");
  const [enabled, E] = useState(false),
    [cycle, C] = useState("monthly"),
    [busy, B] = useState(false),
    [error, Err] = useState(""),
    [ok, O] = useState(""),
    [quote, Q] = useState<number | null>(null),
    [quoteError, QE] = useState("");
  const d = data.data;
  useEffect(() => {
    if (d) {
      E(!!d.enabled);
      C(d.cycle);
    }
  }, [d?.version]);
  useEffect(() => {
    const t = setInterval(data.refresh, 30000);
    return () => clearInterval(t);
  }, []);
  useEffect(() => {
    let active = true;
    Q(null);
    QE("");
    if (!d?.plan) return;
    if (cycle === d.cycle) {
      Q(d.amount_cents);
      QE(d.quote_error || "");
      return;
    }
    api<Row>("/orders/quote", "POST", { plan_id: d.plan.id, cycle })
      .then((q) => {
        if (active) Q(q.amount_cents);
      })
      .catch((e) => {
        if (active) QE(e.message);
      });
    return () => {
      active = false;
    };
  }, [d, cycle, api]);
  const shortfall =
    quote === null ? 0 : Math.max(0, quote - (d?.balance_cents || 0));
  return (
    <section className="card settings-card" aria-label="自动续费设置">
      <div className="section-title">
        <RefreshCw size={20} />
        <div>
          <h2>自动续费</h2>
          <p>到期前一天，使用账户余额续费当前套餐。</p>
        </div>
      </div>
      <Message text={error || data.error} />
      <Message text={ok} good />
      {!d ? (
        <p>正在读取设置…</p>
      ) : (
        <form
          className="stack-form"
          onSubmit={async (e) => {
            e.preventDefault();
            B(true);
            Err("");
            O("");
            try {
              await api("/auto-renewal", "PUT", {
                enabled,
                cycle,
                version: d.version,
              });
              data.refresh();
              O(enabled ? "自动续费已开启" : "自动续费已关闭");
            } catch (e) {
              Err((e as Error).message);
              data.refresh();
            } finally {
              B(false);
            }
          }}
        >
          <Toggle
            label="启用自动余额续费"
            on={enabled}
            disabled={busy || (d.plan?.renewals_paused && !d.enabled)}
            set={(v) => {
              if (!busy) {
                E(v);
                O("");
              }
            }}
          />
          <Field label="自动续费周期">
            <select
              value={cycle}
              disabled={busy || d.plan?.renewals_paused}
              onChange={(e) => {
                C(e.target.value);
                O("");
              }}
            >
              {Object.entries(cycles).map(([key, label]) => (
                <option
                  key={key}
                  value={key}
                  disabled={!!d.plan && d.plan.prices[key] === undefined}
                >
                  {label}
                  {d.plan && d.plan.prices[key] === undefined
                    ? "（暂不支持）"
                    : ""}
                </option>
              ))}
            </select>
          </Field>
          {d.plan ? (
            <>
              <div className="order-breakdown">
                <div>
                  <span>当前套餐</span>
                  <b>{d.plan.name}</b>
                </div>
                <div>
                  <span>到期时间</span>
                  <b>{stamp(d.plan.expires_at)}</b>
                </div>
                <div>
                  <span>计划续费时间</span>
                  <b>{d.plan.renewals_paused ? "已暂停续费" : stamp(d.plan.scheduled_at)}</b>
                </div>
                <div>
                  <span>预计续费金额</span>
                  <b>{quote === null ? "—" : money(quote)}</b>
                </div>
                <div>
                  <span>可用余额</span>
                  <b>{money(d.balance_cents)}</b>
                </div>
              </div>
              <Message text={quoteError} />
              {shortfall > 0 && (
                <p className="info-inline">
                  余额还差 {money(shortfall)}
                  ，请在到期前充值。开启后，余额不足时不会扣款，到期前每 2
                  小时重试。
                </p>
              )}
            </>
          ) : (
            <p className="info-inline">
              当前没有有效套餐，请先购买套餐。到期后不会自动补购。
            </p>
          )}
          {d.enabled && d.plan && d.message && (
            <p className="info-inline">{d.message}</p>
          )}
          <p className="muted">
            按执行时套餐价格与已有长期优惠结算，不收支付手续费、不重置已用流量。有待支付订单时暂停自动续费；到期后停止尝试。续费结果和异常提醒发送至账户邮箱。
          </p>
          <div className="row-actions">
            <button
              className="primary"
              disabled={busy || (enabled && (!d.plan || quote === null))}
            >
              {busy ? "正在保存…" : "保存自动续费设置"}
            </button>
            <a className="secondary" href="/app/wallet">
              充值余额
            </a>
          </div>
        </form>
      )}
    </section>
  );
}
