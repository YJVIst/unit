import { Power, RefreshCw, Trash2 } from "lucide-react";
import { useContext, useState } from "react";
import { Context, Field, Message, stamp, useData } from "../network";
type Domain = {
  id: number;
  origin: string;
  enabled: boolean;
  for_links: boolean;
  checked_at: string | null;
  dns_ok: boolean;
  https_ok: boolean;
  detail: string;
};
export function DomainSettings() {
  const api = useContext(Context),
    data = useData<{ primary: string; domains: Domain[] }>("/admin/domains");
  const [origin, O] = useState(""),
    [busy, B] = useState(false),
    [pending, P] = useState(""),
    [err, E] = useState("");
  async function act(path: string, method: string, body?: unknown) {
    B(true);
    P(path);
    E("");
    try {
      await api(path, method, body);
      data.refresh();
      return true;
    } catch (e) {
      E((e as Error).message);
      return false;
    } finally {
      B(false);
      P("");
    }
  }
  const selected = data.data?.domains.find((d) => d.for_links);
  return (
    <section className="card settings-business">
      <h2>绑定域名</h2>
      <Message text={err || data.error} />
      <Field label="主站网址">
        <input readOnly value={data.data?.primary || ""} />
      </Field>
      <Field label="通知和订阅链接站点">
        <input readOnly value={selected?.origin || data.data?.primary || ""} />
      </Field>
      {selected && (
        <button
          className="secondary"
          disabled={busy}
          onClick={() => act("/admin/domains/0/links", "PUT")}
        >
          恢复使用主站网址
        </button>
      )}
      <form
        className="stack-form"
        onSubmit={async (e) => {
          e.preventDefault();
          if (await act("/admin/domains", "POST", { origin })) O("");
        }}
      >
        <Field label="新增访问域名">
          <input
            required
            value={origin}
            onChange={(e) => O(e.target.value)}
            placeholder="panel.example.com"
            maxLength={253}
          />
        </Field>
        <p className="muted">
          先将域名解析到面板服务器，并配置 HTTPS
          反向代理。检查通过后，点击启用。使用 Turnstile 或 Google reCAPTCHA 时，也需在相应的验证服务中授权新域名。
        </p>
        <button className="primary" disabled={busy}>
          添加域名
        </button>
      </form>
      <div className="domain-list">
        <div className="domain-list-heading">
          <h3>已绑定域名</h3>
          <span className="muted">{data.data?.domains.length || 0} 个</span>
        </div>
        {data.data?.domains.length === 0 && (
          <p className="muted">暂无绑定域名</p>
        )}
        {data.data?.domains.map((d) => (
          <article
            className="domain-row"
            key={d.id}
            aria-label={"访问域名 " + d.origin}
          >
            <div className="domain-row-header">
              <strong>{d.origin}</strong>
              <span className={d.enabled ? "badge green" : "badge red"}>
                {d.enabled ? "已启用" : "未启用"}
              </span>
            </div>
            {d.checked_at ? (
              <div className="domain-checks">
                <span>DNS：{d.dns_ok ? "通过" : "未通过"}</span>
                <span>HTTPS / 本站连接：{d.https_ok ? "通过" : "未通过"}</span>
                <time dateTime={d.checked_at}>
                  检查于 {stamp(d.checked_at)}
                </time>
              </div>
            ) : (
              <p className="muted domain-detail">尚未检查</p>
            )}
            {d.detail && <p className="domain-detail">{d.detail}</p>}
            <div className="row-actions domain-actions">
              <button
                className="secondary"
                disabled={
                  busy || d.for_links || !d.enabled || !d.dns_ok || !d.https_ok
                }
                onClick={() => act(`/admin/domains/${d.id}/links`, "PUT")}
              >
                {d.for_links ? "当前通知和订阅站点" : "用于通知和订阅链接"}
              </button>
              <button
                className="secondary"
                disabled={busy}
                aria-busy={busy && pending === `/admin/domains/${d.id}/check`}
                onClick={() => act(`/admin/domains/${d.id}/check`, "POST", {})}
              >
                <RefreshCw size={15} />
                {busy && pending === `/admin/domains/${d.id}/check`
                  ? "检查中…"
                  : "检查连接"}
              </button>
              <button
                className="secondary"
                disabled={busy || (!d.enabled && !d.https_ok)}
                onClick={() =>
                  act(`/admin/domains/${d.id}`, "PUT", { enabled: !d.enabled })
                }
              >
                <Power size={15} />
                {d.enabled ? "停用" : "启用"}
              </button>
              <button
                className="secondary danger-text"
                disabled={busy}
                onClick={() => {
                  if (confirm(`删除访问域名 ${d.origin}？主站仍可使用。`))
                    act(`/admin/domains/${d.id}`, "DELETE");
                }}
              >
                <Trash2 size={15} />
                删除
              </button>
            </div>
          </article>
        ))}
      </div>
    </section>
  );
}
