import { useContext, useState } from "react";
import {
  Context,
  Field,
  Heading,
  Message,
  Modal,
  stamp,
  useData,
} from "../network";
import { money } from "./operations";
type Row = Record<string, any>;
function go(path: string) {
  history.pushState({}, "", path);
  window.dispatchEvent(new PopStateEvent("popstate"));
}
const methods: Record<string, string> = { alipay: "支付宝", usdt: "USDT" };
const statuses: Record<string, string> = {
  pending: "待处理",
  paid: "已打款",
  rejected: "已驳回并退回余额",
};
export function WalletPage() {
  const api = useContext(Context),
    data = useData<Row>("/wallet", true),
    [modal, M] = useState(""),
    [amount, A] = useState("3"),
    [method, S] = useState(""),
    [address, D] = useState(""),
    [chain, C] = useState("TRC20"),
    [error, E] = useState(""),
    [busy, B] = useState(false),
    [expected, X] = useState(0),
    [key, K] = useState("");
  const labels: Record<string, string> = {
    metered_usage: "按流量计费",
    admin_adjustment: "管理员调整",
    purchase: "套餐支付",
    payment_hold: "支付余额锁定",
    payment_release: "取消订单退回",
    late_payment_credit: "迟到款项入账",
    commission: "邀请返现",
    topup: "余额充值",
    withdrawal_hold: "提现申请扣除",
    withdrawal_return: "提现驳回退回",
  };
  function open(kind: string) {
    E("");
    M(kind);
    K(crypto.randomUUID());
    X(data.data?.balance_cents || 0);
    S(data.data?.withdrawal_methods?.[0] || "");
    D("");
  }
  return (
    <>
      <Heading title="我的余额" />
      <Message text={error || data.error} />
      <section className="card wallet-hero">
        <span>可用余额</span>
        <strong>{money(data.data?.balance_cents || 0)}</strong>
        {!!data.data?.metered_pending_cents && (
          <small>可用余额已扣除待结流量费 {money(data.data.metered_pending_cents)}，入账后可在流水中查看。</small>
        )}
        <div className="row-actions">
          <button className="primary" onClick={() => open("topup")}>
            充值余额
          </button>
          {data.data?.withdrawal_enabled &&
            data.data?.withdrawal_methods?.length > 0 && (
              <button
                className="secondary"
                disabled={!data.data.balance_cents}
                onClick={() => open("withdraw")}
              >
                申请提现
              </button>
            )}
        </div>
      </section>
      {!!data.data?.withdrawals?.length && (
        <section className="card">
          <h2>提现记录</h2>
          <div className="table-scroll">
            <table>
              <thead>
                <tr>
                  <th>申请时间</th>
                  <th>金额</th>
                  <th>方式</th>
                  <th>状态</th>
                  <th>工单</th>
                </tr>
              </thead>
              <tbody>
                {data.data.withdrawals.map((w: Row) => (
                  <tr key={w.id}>
                    <td>{stamp(w.created_at)}</td>
                    <td>{money(w.amount_cents)}</td>
                    <td>{methods[w.method]}</td>
                    <td>{statuses[w.status]}</td>
                    <td>
                      <button
                        className="text-button"
                        onClick={() => go("/app/tickets")}
                      >
                        #{w.ticket_id}
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      )}
      <section className="card">
        <div className="card-heading">
          <h2>余额流水</h2>
          <span className="muted">最近 100 条</span>
        </div>
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>类型</th>
                <th>变动金额</th>
                <th>变动后余额</th>
                <th>时间</th>
              </tr>
            </thead>
            <tbody>
              {data.data?.items.map((v: Row) => (
                <tr key={v.id}>
                  <td>{labels[v.kind] || v.kind}</td>
                  <td>
                    {v.delta_cents > 0 ? "+" : ""}
                    {money(v.delta_cents)}
                  </td>
                  <td>{money(v.balance_after)}</td>
                  <td>{stamp(v.created_at)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
      {modal && (
        <Modal
          title={modal === "topup" ? "充值余额" : "申请提现"}
          close={() => !busy && M("")}
        >
          <form
            className="stack-form"
            onSubmit={async (e) => {
              e.preventDefault();
              B(true);
              E("");
              try {
                if (modal === "topup") {
                  if (!/^\d+(\.\d{1,2})?$/.test(amount))
                    throw Error("请输入精确到分的金额");
                  const o = await api<Row>("/wallet/topup", "POST", {
                    amount_cents: Math.round(Number(amount) * 100),
                    idempotency: key,
                  });
                  go("/app/checkout?id=" + o.id);
                } else {
                  await api("/wallet/withdraw", "POST", {
                    method,
                    destination: address,
                    chain: method === "usdt" ? chain : "",
                    expected_cents: expected,
                    idempotency: key,
                  });
                  M("");
                  data.refresh();
                }
              } catch (e) {
                E((e as Error).message);
              } finally {
                B(false);
              }
            }}
          >
            <Message text={error} />
            {modal === "topup" ? (
              <Field
                label="充值金额（元）"
                hint="最低 3 元，确认后选择支付方式。"
              >
                <input
                  type="number"
                  min="3"
                  max="100000"
                  step="0.01"
                  required
                  value={amount}
                  onChange={(e) => A(e.target.value)}
                />
              </Field>
            ) : (
              <>
                <div className="info-inline">
                  本次申请全部可用余额 {money(expected)}
                  。提交后余额扣除并生成提现工单；驳回时退回余额。
                </div>
                <Field label="提现方式">
                  <select
                    value={method}
                    onChange={(e) => {
                      S(e.target.value);
                      D("");
                    }}
                  >
                    {data.data?.withdrawal_methods.map((m: string) => (
                      <option value={m} key={m}>
                        {methods[m]}
                      </option>
                    ))}
                  </select>
                </Field>
                {method === "usdt" && (
                  <Field label="交易链">
                    <select value={chain} onChange={(e) => C(e.target.value)}>
                      <option>TRC20</option>
                      <option>ERC20</option>
                      <option>BEP20</option>
                    </select>
                  </Field>
                )}
                <Field
                  label={method === "alipay" ? "支付宝手机号" : "USDT 收款地址"}
                >
                  <input
                    required
                    maxLength={100}
                    autoComplete="off"
                    value={address}
                    onChange={(e) => D(e.target.value)}
                  />
                </Field>
                {method === "usdt" && (
                  <p className="muted">
                    申请金额以人民币记录。实际 USDT
                    数量及汇率由管理员在工单中确认，请核对地址和交易链。
                  </p>
                )}
              </>
            )}
            <button className="primary" disabled={busy}>
              {busy
                ? "提交中…"
                : modal === "topup"
                  ? "创建充值订单"
                  : "确认提交提现"}
            </button>
          </form>
        </Modal>
      )}
    </>
  );
}
export function WithdrawalReview({
  w,
  admin,
  done,
}: {
  w: Row;
  admin: boolean;
  done: () => void;
}) {
  const api = useContext(Context),
    [status, S] = useState("paid"),
    [reference, R] = useState(""),
    [reason, V] = useState(""),
    [busy, B] = useState(false),
    [err, E] = useState("");
  return (
    <section className="withdrawal-detail">
      <h3>提现申请 · {statuses[w.status]}</h3>
      <dl>
        <dt>金额</dt>
        <dd>{money(w.amount_cents)} CNY</dd>
        <dt>方式</dt>
        <dd>
          {methods[w.method]} {w.chain}
        </dd>
        <dt>收款信息</dt>
        <dd className="mono wrap">{w.destination}</dd>
        {w.reference && (
          <>
            <dt>凭证</dt>
            <dd>{w.reference}</dd>
          </>
        )}
      </dl>
      {admin && w.status === "pending" && (
        <form
          className="stack-form"
          onSubmit={async (e) => {
            e.preventDefault();
            B(true);
            E("");
            try {
              await api("/admin/withdrawals/" + w.id, "POST", {
                status,
                reference,
                reason,
              });
              done();
            } catch (e) {
              E((e as Error).message);
            } finally {
              B(false);
            }
          }}
        >
          <Message text={err} />
          <Field label="处理结果">
            <select value={status} onChange={(e) => S(e.target.value)}>
              <option value="paid">已完成线下打款</option>
              <option value="rejected">驳回并退回余额</option>
            </select>
          </Field>
          {status === "paid" && (
            <Field label="打款凭证 / 链上交易 ID">
              <input
                required
                maxLength={200}
                value={reference}
                onChange={(e) => R(e.target.value)}
              />
            </Field>
          )}
          <Field label="处理说明">
            <textarea
              required
              minLength={3}
              maxLength={2000}
              value={reason}
              onChange={(e) => V(e.target.value)}
              placeholder="填写核对结果；USDT 请记录实际金额和汇率"
            />
          </Field>
          <p className="muted">此操作记录处理结果，不会自动向外部账户转账。</p>
          <button className="primary" disabled={busy}>
            确认处理提现
          </button>
        </form>
      )}
    </section>
  );
}
export function ManualOrder({
  order,
  close,
  done,
}: {
  order: Row;
  close: () => void;
  done: () => void;
}) {
  const api = useContext(Context),
    [status, S] = useState("paid"),
    [reason, V] = useState(""),
    [reference, R] = useState(""),
    [err, E] = useState(""),
    [busy, B] = useState(false);
  const amount =
    order.amount_cents +
    (order.fee_cents || 0) -
    (order.payment_status === "pending" ? order.balance_cents : 0);
  return (
    <Modal title="人工处理订单" close={close}>
      <form
        className="stack-form"
        onSubmit={async (e) => {
          e.preventDefault();
          B(true);
          E("");
          try {
            await api("/admin/orders/" + order.id + "/settle", "POST", {
              status,
              reason,
              reference,
              external_cents: amount,
            });
            done();
          } catch (e) {
            E((e as Error).message);
          } finally {
            B(false);
          }
        }}
      >
        <Message text={err} />
        <p className="wrap">订单 {order.number}</p>
        <Field label="处理结果">
          <select value={status} onChange={(e) => S(e.target.value)}>
            <option value="paid">确认收款并完成订单</option>
            <option value="cancelled">取消订单并释放锁定余额</option>
          </select>
        </Field>
        {status === "paid" && (
          <>
            <div className="info-inline">
              请先核实外部实际到账 {money(amount)}
              。确认后将开通套餐或增加充值余额，系统保留操作记录。
            </div>
            <Field label="收款凭证 / 商户交易号">
              <input
                required
                maxLength={200}
                value={reference}
                onChange={(e) => R(e.target.value)}
              />
            </Field>
          </>
        )}
        <Field label="处理原因">
          <textarea
            required
            minLength={3}
            maxLength={2000}
            value={reason}
            onChange={(e) => V(e.target.value)}
          />
        </Field>
        <button className="primary" disabled={busy}>
          确认处理
        </button>
      </form>
    </Modal>
  );
}
