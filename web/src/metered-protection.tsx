import { useContext, useState } from "react";
import { ShieldCheck } from "lucide-react";
import { Context, Field, Modal, Message } from "./network";

export type Protection = {
  daily_cents: number;
  monthly_cents: number;
  alert_cents: number;
  version: number;
  balance_cents: number;
  today_cents: number;
  month_cents: number;
  total_cents: number;
  pending_cents: number;
  estimate_days: number | null;
};

const money = (cents: number) => "¥" + (cents / 100).toFixed(2);
function cents(value: string) {
  const text = value.trim();
  if (!text) return 0;
  if (!/^\d{1,10}(?:\.\d{1,2})?$/.test(text))
    throw Error("请填写非负金额，最多保留两位小数。");
  const [yuan, fen = ""] = text.split(".");
  const result = Number(yuan) * 100 + Number(fen.padEnd(2, "0"));
  if (result > 100_000_000_000) throw Error("每项金额不能超过 10 亿元。");
  return result;
}

function Settings({
  initial,
  grant,
  close,
  saved,
}: {
  initial: Protection;
  grant: number;
  close: () => void;
  saved: () => void;
}) {
  const api = useContext(Context);
  const [busy, setBusy] = useState(false),
    [error, setError] = useState("");
  const fields = [
    ["daily_cents", "每日上限"],
    ["monthly_cents", "每月上限"],
    ["alert_cents", "低余额提醒"],
  ] as const;
  return (
    <Modal
      title="按量消费保护"
      close={() => {
        if (!busy) close();
      }}
    >
      <form
        className="metered-settings"
        onSubmit={async (event) => {
          event.preventDefault();
          if (busy) return;
          const form = new FormData(event.currentTarget);
          setBusy(true);
          setError("");
          try {
            const amounts = Object.fromEntries(
              fields.map(([key]) => [key, cents(String(form.get(key) ?? ""))]),
            );
            await api("/subscription/metered/limits", "POST", {
              ...amounts,
              version: initial.version,
              expected_grant: grant,
            });
            saved();
          } catch (e) {
            setError((e as Error).message);
            setBusy(false);
          }
        }}
      >
        <p>
          仅统计本账户的按量流量费，切换按量套餐后继续累计。留空或填 0
          可关闭对应设置。
        </p>
        {fields.map(([key, label]) => (
          <Field key={key} label={label + "（元）"}>
            <input
              name={key}
              type="text"
              inputMode="decimal"
              placeholder="未开启"
              maxLength={13}
              defaultValue={initial[key] ? (initial[key] / 100).toFixed(2) : ""}
            />
          </Field>
        ))}
        <p>
          保存时先结清已上报的费用。如果已达到新上限，节点会暂停。提高或取消上限后，符合条件的账户自动恢复。
        </p>
        <p>
          可用余额达到或低于提醒线时，通过已配置的邮件或 Telegram
          每天最多提醒一次。
        </p>
        <Message text={error} />
        <button className="primary" disabled={busy}>
          {busy ? "正在保存…" : "保存设置"}
        </button>
      </form>
    </Modal>
  );
}

export function MeteredProtection({
  data: p,
  grant,
  limit,
  refresh,
}: {
  data: Protection;
  grant: number;
  limit?: string;
  refresh: () => void;
}) {
  const [editing, edit] = useState<Protection | null>(null);
  const periods = [
    ["今日", p.today_cents, p.daily_cents],
    ["本月", p.month_cents, p.monthly_cents],
  ] as const;
  return (
    <section className="card metered-protection">
      <div className="metered-heading">
        <h2>
          <ShieldCheck size={19} aria-hidden />
          消费保护
        </h2>
        <button className="secondary" onClick={() => edit(p)}>
          设置保护
        </button>
      </div>
      <div className="metered-stats">
        {periods.map(([label, spent, cap]) => (
          <div key={label}>
            <span>{label}消费</span>
            <strong>{money(spent)}</strong>
            {cap > 0 ? (
              <>
                <progress
                  aria-label={label + "消费进度"}
                  value={Math.min(spent, cap)}
                  max={cap}
                />
                <small>
                  上限 {money(cap)} · 剩余 {money(Math.max(0, cap - spent))}
                </small>
              </>
            ) : (
              <small>未设上限</small>
            )}
          </div>
        ))}
        <div>
          <span>累计消费</span>
          <strong>{money(p.total_cents)}</strong>
          <small>含待结算 {money(p.pending_cents)}</small>
        </div>
        <div>
          <span>可用余额</span>
          <strong>{money(p.balance_cents)}</strong>
          <small>
            {p.estimate_days === null
              ? "暂无近期消费"
              : p.balance_cents === 0
                ? "余额已用尽"
                : p.estimate_days < 0.1
                  ? "预计可用不足 0.1 天"
                  : "预计可用 " + p.estimate_days + " 天"}
          </small>
        </div>
      </div>
      {limit && (
        <div className="info-inline">
          已达到{limit === "daily" ? "今日" : "本月"}上限，节点已暂停。
          {limit === "daily" ? "明日" : "下月 1 日"}
          零点重新检查，充值不会取消上限。
        </div>
      )}
      {p.alert_cents > 0 && p.balance_cents <= p.alert_cents ? (
        <div className="info-inline">
          可用余额已达到或低于提醒线 {money(p.alert_cents)}。
          <a href="/app/wallet">前往充值</a>
        </div>
      ) : null}
      <p>
        按香港时间每日及每月 1 日零点重置上限。按近 7
        日平均消费估算可用天数，首次消费不足 7 日按实际天数计算。
        {p.alert_cents > 0
          ? "提醒线 " + money(p.alert_cents) + "。"
          : "低余额提醒未开启。"}
      </p>
      {editing && (
        <Settings
          initial={editing}
          grant={grant}
          close={() => edit(null)}
          saved={() => {
            edit(null);
            refresh();
          }}
        />
      )}
    </section>
  );
}
