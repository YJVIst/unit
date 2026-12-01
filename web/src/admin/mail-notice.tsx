import { useContext, useRef, useState } from "react";
import { Context, Field, Message, Modal } from "../network";

type Plan = { id: number; name: string; enabled: boolean };
type Audience = { scope: "all" | "plans" | "no_plan"; plan_ids: number[] };
type Preview = { count: number; fingerprint: string };

export function MailNotice({
  plans,
  refresh,
}: {
  plans: Plan[] | undefined;
  refresh: () => void;
}) {
  const api = useContext(Context);
  const [audience, setAudience] = useState<Audience>({
    scope: "all",
    plan_ids: [],
  });
  const [message, setMessage] = useState("");
  const [key, setKey] = useState(() => crypto.randomUUID());
  const [preview, setPreview] = useState<Preview | null>(null);
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const [error, setError] = useState("");
  const [success, setSuccess] = useState("");
  const scopeLabel =
    audience.scope === "all"
      ? "全部启用账户"
      : audience.scope === "no_plan"
        ? "无套餐用户"
        : "指定套餐：" +
          (plans || [])
            .filter((p) => audience.plan_ids.includes(p.id))
            .map((p) => p.name)
            .join("、");
  const invalidate = () => {
    setPreview(null);
    setKey(crypto.randomUUID());
    setError("");
    setSuccess("");
  };
  const loadPreview = async () => {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setConfirm(true);
    setError("");
    setPreview(null);
    try {
      setPreview(
        await api<Preview>("/admin/mail-notice/preview", "POST", audience),
      );
    } catch (e) {
      setError((e as Error).message);
    } finally {
      pending.current = false;
      setBusy(false);
    }
  };
  const send = async () => {
    if (pending.current || !preview?.count) return;
    pending.current = true;
    setBusy(true);
    setError("");
    try {
      const r = await api<{ queued: number }>("/admin/mail-notice", "POST", {
        message,
        idempotency: key,
        audience,
        fingerprint: preview.fingerprint,
      });
      setSuccess(`已加入投递队列：${r.queued} 位用户`);
      setMessage("");
      setKey(crypto.randomUUID());
      setPreview(null);
      setConfirm(false);
      refresh();
    } catch (e) {
      setError((e as Error).message);
    } finally {
      pending.current = false;
      setBusy(false);
    }
  };
  return (
    <section className="card settings-business">
      <h3>发送站点通知</h3>
      <Message text={success} good />
      {!confirm && <Message text={error} />}
      <Field label="发送范围">
        <select
          value={audience.scope}
          disabled={busy}
          onChange={(e) => {
            invalidate();
            setAudience({
              scope: e.target.value as Audience["scope"],
              plan_ids: [],
            });
          }}
        >
          <option value="all">全部启用账户</option>
          <option value="plans">指定套餐用户</option>
          <option value="no_plan">无套餐用户</option>
        </select>
      </Field>
      {audience.scope === "plans" && (
        <fieldset
          className="plan-bindings notice-plan-bindings"
          disabled={busy}
        >
          <legend>选择套餐（可多选）</legend>
          {plans === undefined ? (
            <p>正在加载套餐…</p>
          ) : plans.length === 0 ? (
            <p>暂无可选择的套餐</p>
          ) : (
            plans.map((plan) => (
              <label key={plan.id}>
                <input
                  type="checkbox"
                  checked={audience.plan_ids.includes(plan.id)}
                  onChange={(e) => {
                    invalidate();
                    setAudience({
                      ...audience,
                      plan_ids: e.target.checked
                        ? [...audience.plan_ids, plan.id]
                        : audience.plan_ids.filter((id) => id !== plan.id),
                    });
                  }}
                />
                <span>
                  {plan.name}
                  {!plan.enabled && <small>已停用</small>}
                </span>
              </label>
            ))
          )}
        </fieldset>
      )}
      {audience.scope !== "all" && (
        <p className="muted">
          仅发送给启用账户；到期或已撤销的套餐按无套餐处理，流量耗尽或订阅冻结不影响套餐归属。
        </p>
      )}
      <Field label="通知正文">
        <textarea
          rows={4}
          maxLength={8000}
          value={message}
          disabled={busy}
          onChange={(e) => {
            invalidate();
            setMessage(e.target.value);
          }}
        />
      </Field>
      <button
        className="primary"
        disabled={
          !message.trim() ||
          busy ||
          (audience.scope === "plans" && !audience.plan_ids.length)
        }
        onClick={loadPreview}
      >
        发送站点通知
      </button>
      {confirm && (
        <Modal
          title="确认发送站点通知"
          close={() => {
            if (!pending.current) {
              setConfirm(false);
              setError("");
            }
          }}
        >
          <p className="document-body">发送范围：{scopeLabel}</p>
          <p role="status">
            {preview
              ? `符合条件：${preview.count} 位用户`
              : busy
                ? "正在核对收件人数…"
                : "尚未获取收件人数"}
          </p>
          {preview?.count === 0 && (
            <p>所选范围没有可发送的启用账户，请调整范围。</p>
          )}
          <p className="document-body">{message}</p>
          <Message text={error} />
          <div className="notice-actions">
            <button
              className="primary"
              disabled={busy || !preview?.count}
              onClick={send}
            >
              {busy && preview ? "正在加入队列…" : "确认发送"}
            </button>
            <button className="secondary" disabled={busy} onClick={loadPreview}>
              刷新收件人数
            </button>
            <button
              className="secondary"
              disabled={busy}
              onClick={() => {
                setConfirm(false);
                setError("");
              }}
            >
              取消
            </button>
          </div>
        </Modal>
      )}
    </section>
  );
}
