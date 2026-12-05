import { RichText } from "./rich-text";
import { PurchaseModal } from "./operations";
import { planCycles, storePrices } from "./plan-prices";
import { PageSize, usePageSize } from "./pagination";
export { WalletPage } from "./wallet";

import { Copy, Gift, ShoppingBag, Wallet } from "lucide-react";
import { useContext, useState } from "react";
import {
  bytes,
  Context,
  Modal,
  Field,
  Heading,
  Message,
  stamp,
  useData,
} from "./network";
export const cycles: Record<string, string> = {
  ...planCycles,
  once: "一次性",
};
const money = (n: number) => "¥" + (n / 100).toFixed(2);
type Row = Record<string, any>;
function Pager({
  data,
  change,
  size,
  onSize,
}: {
  size?: number;
  onSize?: (n: number) => void;
  data: Row | null;
  change: (p: number) => void;
}) {
  return (
    data && (
      <div className="pager">
        <span>共 {data.total} 条</span>
        {onSize && <PageSize size={size || 20} change={onSize} />}
        <div>
          <button
            className="secondary"
            disabled={data.page <= 1}
            onClick={() => change(data.page - 1)}
          >
            上一页
          </button>
          <span>{data.page}</span>
          <button
            className="secondary"
            disabled={data.page * data.page_size >= data.total}
            onClick={() => change(data.page + 1)}
          >
            下一页
          </button>
        </div>
      </div>
    )
  );
}
const orderTypes: Record<string, string> = {
    new: "新购",
    renew: "续费",
    change: "更换套餐",
    reset: "重置流量",
    topup: "余额充值",
  },
  orderStatus: Record<string, string> = {
    pending: "待支付",
    paid: "已支付",
    cancelled: "已取消",
  },
  commissionStatus: Record<string, string> = {
    none: "无佣金",
    pending: "待结算",
    credited: "已入余额",
    cancelled: "已取消",
  };
export function OrdersPage() {
  const admin = false;
  const [size, S] = usePageSize("orders");
  const params = new URLSearchParams(location.search),
    userId = admin ? params.get("user_id") : null;
  const api = useContext(Context),
    [page, setPage] = useState(1),
    [q, setQ] = useState(""),
    [status, setStatus] = useState(
      admin && params.get("status") === "review" ? "review" : "",
    ),
    data = useData<Row>(
      `${admin ? "/admin" : ""}/orders?page=${page}&page_size=${size}&q=${encodeURIComponent(q)}&status=${status}${userId ? `&user_id=${encodeURIComponent(userId)}` : ""}`,
      true,
    ),
    [error, err] = useState(""),
    [busy, setBusy] = useState<number | null>(null);
  const [manual, setManual] = useState<Row | null>(null);
  const [refund, setRefund] = useState<Row | null>(null);
  const [reference, setReference] = useState("");
  return (
    <>
      <Heading
        title={admin ? (userId ? "TA的订单" : "订单管理") : "我的订单"}
        sub={
          userId ? `用户 #${userId} · ${params.get("email") || ""}` : undefined
        }
      />
      {userId && (
        <p>
          <a href="/admin/users">返回用户管理</a> ·{" "}
          <a href="/admin/orders">查看全部订单</a>
        </p>
      )}
      <Message text={error || data.error} />
      <section className="card">
        <div className="business-toolbar">
          <Field label="搜索订单">
            <input
              placeholder="订单号、邮箱或套餐"
              value={q}
              onChange={(e) => {
                setQ(e.target.value);
                setPage(1);
              }}
            />
          </Field>
          <Field label="订单状态">
            <select
              value={status}
              onChange={(e) => {
                setStatus(e.target.value);
                setPage(1);
              }}
            >
              <option value="">全部状态</option>
              {admin && <option value="review">异常收款待退款</option>}
              {Object.entries(orderStatus).map(([k, v]) => (
                <option key={k} value={k}>
                  {v}
                </option>
              ))}
            </select>
          </Field>
        </div>
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>订单号</th>
                {admin && <th>用户</th>}
                <th>类型</th>
                <th>套餐计划</th>
                <th>周期</th>
                <th>支付金额</th>
                <th>订单状态</th>
                <th>佣金金额</th>
                <th>佣金状态</th>
                <th>创建时间</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {data.data?.items.map((o: Row) => (
                <tr key={o.id}>
                  <td className="mono">{o.number}</td>
                  {admin && <td>{o.email}</td>}
                  <td>{o.auto_renew ? "自动续费" : orderTypes[o.kind]}</td>
                  <td>{o.plan_name}</td>
                  <td>{cycles[o.cycle]}</td>
                  <td>
                    {money(o.amount_cents + (o.fee_cents || 0))}
                    {o.fee_cents > 0 && (
                      <small>含手续费 {money(o.fee_cents)}</small>
                    )}
                  </td>
                  <td>
                    <span
                      className={
                        "badge " + (o.status === "paid" ? "green" : "neutral")
                      }
                    >
                      {orderStatus[o.status]}
                    </span>
                    {o.cancel_reason && (
                      <small className="order-cancel-reason">
                        {o.cancel_reason}
                      </small>
                    )}
                    {o.payment_status === "review" && (
                      <small className="badge red">异常收款待退款</small>
                    )}
                    {o.payment_status === "refunded" && (
                      <small>
                        已确认外部退款：{o.payment_review?.reference}
                      </small>
                    )}
                    {o.payment_status === "credited" && (
                      <small>到账款项已转入余额</small>
                    )}
                  </td>
                  <td>{money(o.commission_cents)}</td>
                  <td>{commissionStatus[o.commission_status]}</td>
                  <td>{stamp(o.created_at)}</td>
                  {admin ? (
                    <td>
                      {o.payment_status === "review" && (
                        <button
                          className="text-button"
                          onClick={() => {
                            setRefund(o);
                            setReference("");
                            err("");
                          }}
                        >
                          处理退款
                        </button>
                      )}
                      {o.status === "pending" && (
                        <button
                          className="text-button"
                          onClick={() => setManual(o)}
                        >
                          人工处理
                        </button>
                      )}
                    </td>
                  ) : (
                    <td>
                      {o.status === "pending" && (
                        <div className="row-actions">
                          {[
                            ["pay", "去支付"],
                            ["cancel", "取消"],
                          ].map(([action, label]) => (
                            <button
                              key={action}
                              className="text-button"
                              disabled={busy !== null}
                              onClick={async () => {
                                setBusy(o.id);
                                err("");
                                try {
                                  if (action === "pay") {
                                    history.pushState(
                                      {},
                                      "",
                                      "/app/checkout?id=" + o.id,
                                    );
                                    window.dispatchEvent(
                                      new PopStateEvent("popstate"),
                                    );
                                    return;
                                  }
                                  await api(
                                    "/orders/" + o.id + "/" + action,
                                    "POST",
                                    {},
                                  );
                                  data.refresh();
                                } catch (e) {
                                  err((e as Error).message);
                                } finally {
                                  setBusy(null);
                                }
                              }}
                            >
                              {label}
                            </button>
                          ))}
                        </div>
                      )}
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
          {data.data && !data.data.items.length && (
            <div className="empty">
              <ShoppingBag />
              <p>暂无订单</p>
            </div>
          )}
        </div>
        <Pager
          data={data.data}
          change={setPage}
          size={size}
          onSize={(n) => {
            S(n);
            setPage(1);
          }}
        />
      </section>
    </>
  );
}
export function StorePage() {
  const api = useContext(Context),
    data = useData<Row>("/subscription"),
    [busy, setBusy] = useState(false),
    [error, setError] = useState(""),
    [plan, P] = useState<Row | null>(null);
  const availablePlans = data.data?.plans.map((p: Row) => ({
    ...p,
    prices: storePrices(p.prices, p.id, data.data?.grant, p.renewals_paused),
  }));
  return (
    <>
      <Heading title="购买套餐" sub="续费只延长有效期，不重置流量。" />
      <Message text={data.error} />
      <div className="plan-grid">
        {availablePlans?.map((p: Row) => (
          <section className="card plan-card" key={p.id}>
            <h2>{p.name}</h2>
            {p.description && (
              <RichText className="plan-description" source={p.description} />
            )}
            {p.renewals_paused && <small>已暂停续费</small>}
            {p.metered_rate ? (
              <>
                <strong>{money(p.metered_rate)} / GB</strong>
                <p>最低开通及恢复余额 {money(p.metered_min)}</p>
              </>
            ) : (
              <strong>{bytes(p.traffic_bytes)}</strong>
            )}
            <p>
              {p.device_limit
                ? p.device_limit + " 个在线出口 IP"
                : "不限在线出口 IP"}
            </p>
            <button
              className="primary"
              disabled={
                p.metered_rate
                  ? data.data?.grant?.plan_id === p.id
                  : !Object.keys(p.prices).length
              }
              onClick={() => {
                setError("");
                P({ ...p, expected_grant: data.data?.grant?.id ?? null });
              }}
            >
              {p.metered_rate && data.data?.grant?.plan_id === p.id
                ? "当前套餐"
                : "选择套餐"}
            </button>
          </section>
        ))}
      </div>
      {plan && plan.metered_rate > 0 && (
        <Modal
          title={"开通" + plan.name}
          close={() => {
            if (!busy) P(null);
          }}
        >
          <div className="stack-form">
            <p>
              每 GB {money(plan.metered_rate)}
              ，上传和下载按节点倍率计算。可用余额随用量上报更新，流量费累计满 ¥1 合并扣款。连续 5 分钟没有新增用量时，系统会结清已满 1 分的尾款。
            </p>
            <p>
              钱包余额 {money(data.data?.balance_cents ?? 0)}
              ，开通及恢复至少需要 {money(plan.metered_min)}
              。余额耗尽时自动暂停。
            </p>
            {plan.expected_grant && (
              <p>
                确认后将替换当前套餐，剩余固定额度及有效期一并结束，无折抵。原按量套餐已使用的流量仍按原价结算。
              </p>
            )}
            <Message text={error} />
            {(data.data?.balance_cents ?? 0) < plan.metered_min ? (
              <a className="primary" href="/app/wallet">
                前往钱包充值
              </a>
            ) : (
              <button
                className="primary"
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  setError("");
                  try {
                    await api("/subscription/metered", "POST", {
                      plan_id: plan.id,
                      version: plan.version,
                      expected_grant: plan.expected_grant,
                    });
                    P(null);
                    data.refresh();
                  } catch (e) {
                    setError((e as Error).message);
                    data.refresh();
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                确认开通
              </button>
            )}
          </div>
        </Modal>
      )}
      {plan && !plan.metered_rate && (
        <PurchaseModal
          plan={plan}
          close={() => P(null)}
          done={(id) => {
            history.pushState({}, "", "/app/checkout?id=" + id);
            window.dispatchEvent(new PopStateEvent("popstate"));
          }}
        />
      )}
    </>
  );
}
export function InvitationsPage() {
  const api = useContext(Context),
    data = useData<Row>("/invitations"),
    [count, set] = useState(1),
    [error, err] = useState(""),
    [message, msg] = useState(""),
    [busy, b] = useState(false);
  return (
    <>
      <Heading
        title="我的邀请"
        sub="邀请码仅可使用一次，返现于订单支付成功后结算。"
      />
      <Message text={error || data.error} />
      <Message text={message} good />
      <div className="business-metrics">
        <section className="card">
          <Gift />
          <span>已邀请用户</span>
          <strong>{data.data?.invited || 0}</strong>
        </section>
        <section className="card">
          <Wallet />
          <span>累计返现</span>
          <strong>{money(data.data?.earned_cents || 0)}</strong>
        </section>
        <section className="card">
          <span>购买套餐返现比例</span>
          <strong>{(data.data?.commission_bps || 0) / 100}%</strong>
          <small>
            {data.data?.commission_first_only
              ? "仅被邀请人的首次付费套餐订单返利"
              : "付费套餐购买与续费均可返利"}
            ；充值与流量重置不参与。
          </small>
        </section>
      </div>
      <section className="card">
        <div className="business-toolbar">
          <Field label="生成数量">
            <input
              type="number"
              min={1}
              max={100}
              value={count}
              onChange={(e) => set(+e.target.value)}
            />
          </Field>
          <button
            className="primary"
            disabled={busy}
            onClick={async () => {
              b(true);
              err("");
              try {
                await api("/invitations", "POST", { count });
                data.refresh();
              } catch (e) {
                err((e as Error).message);
              } finally {
                b(false);
              }
            }}
          >
            生成邀请码
          </button>
          <small>
            最多保留 {data.data?.code_limit || 0} 个
            {data.data?.reusable ? "可循环使用" : "未使用"}邀请码
          </small>
        </div>
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>邀请码</th>
                <th>状态</th>
                <th>创建时间</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {data.data?.codes.map((v: Row) => (
                <tr key={v.code}>
                  <td className="mono">{v.code}</td>
                  <td>
                    <span className={"badge " + (v.used ? "neutral" : "green")}>
                      {v.used
                        ? "已使用"
                        : data.data?.reusable
                          ? "可循环使用"
                          : "可使用"}
                    </span>
                  </td>
                  <td>
                    {stamp(v.created_at)}
                    <small className="muted">
                      {" "}
                      · 已使用 {v.use_count ?? (v.used ? 1 : 0)} 次
                    </small>
                  </td>
                  <td>
                    {!v.used && (
                      <button
                        className="text-button"
                        onClick={async () => {
                          try {
                            await navigator.clipboard.writeText(
                              location.origin + "/register?invite=" + v.code,
                            );
                            msg("邀请链接已复制");
                          } catch {
                            err("复制失败，请选择邀请码复制");
                          }
                        }}
                      >
                        <Copy size={14} />
                        复制邀请链接
                      </button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
    </>
  );
}
