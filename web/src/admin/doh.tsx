import { DohServicePanel } from "./doh-service";
import { useEffect, useRef, useState } from "react";
import { Globe, RefreshCw } from "lucide-react";
import {
  api,
  Field,
  Notice,
  PageHeading,
  navigate,
  useRemote,
} from "../app-shared";
import { Message, Toggle } from "../network";

export type DohSettings = {
  enabled: boolean;
  provider: "cloudflare";
  has_key: boolean;
  zone_id: string;
  zone_name: string;
  hostname: string;
  proxied: boolean;
  version: number;
  verified_at: string | null;
  domain: string;
  resolver_ready: boolean;
  stage: string;
};
type Zone = { id: string; name: string; status: string; account: string };
export const dohChanged = () =>
  window.dispatchEvent(new Event("astriva:doh-settings"));

export function BuiltinDohSettings() {
  const data = useRemote<DohSettings>("/admin/doh");
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const d = data.data;
  useEffect(() => {
    if (d && enabled === null) setEnabled(d.enabled);
  }, [d, enabled]);
  return (
    <section className="card settings-card builtin-doh-settings">
      <h2>内置私有 DoH</h2>
      <Notice text={error || data.error} />
      <Message text={message} good />
      {d && enabled !== null ? (
        <form
          onSubmit={async (e) => {
            e.preventDefault();
            setBusy(true);
            setError("");
            setMessage("");
            try {
              const next = await api<DohSettings>("/admin/doh", "PUT", {
                enabled,
                version: d.version,
              });
              setEnabled(next.enabled);
              data.refresh();
              dohChanged();
              setMessage(
                next.enabled
                  ? "已启用，可在左侧 DoH 中配置 DNS 供应商"
                  : "已关闭，供应商配置已保留",
              );
            } catch (e) {
              setError((e as Error).message);
            } finally {
              setBusy(false);
            }
          }}
        >
          <Toggle label="启用私有 DoH" on={enabled} set={setEnabled} />
          <p className="muted">
            启用后在左侧 DoH 中配置供应商、私有解析记录与套餐授权。
          </p>
          <div className="row-actions">
            <button className="primary" disabled={busy}>
              {busy ? "保存中…" : "保存开关"}
            </button>
            {d.enabled && (
              <button
                type="button"
                className="secondary"
                onClick={() => navigate("/admin/doh/providers")}
              >
                配置 DNS 供应商
              </button>
            )}
          </div>
        </form>
      ) : (
        <p className="muted">正在加载…</p>
      )}
    </section>
  );
}

export function DohProvidersPage() {
  const data = useRemote<DohSettings>("/admin/doh");
  const [form, setForm] = useState<DohSettings | null>(null);
  const [token, setToken] = useState("");
  const [zones, setZones] = useState<Zone[]>([]);
  const [zonesLoaded, setZonesLoaded] = useState(false);
  const [zonesError, setZonesError] = useState("");
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const [reload, setReload] = useState(0);
  const request = useRef(0);
  const verifiedToken = useRef<string | null>(null);
  useEffect(() => {
    if (data.data && !form) setForm(data.data);
  }, [data.data, form]);
  // Debounce pastes/typing; stale responses can never validate a newer token.
  useEffect(() => {
    const id = ++request.current;
    const current = token.trim();
    verifiedToken.current = null;
    setZonesLoaded(false);
    setZones([]);
    setZonesError("");
    setLoading(false);
    if (
      !form?.enabled ||
      (!current && !form.has_key) ||
      (current && current.length < 20)
    )
      return;
    let active = true;
    const timer = window.setTimeout(
      async () => {
        setLoading(true);
        try {
          const result = await api<{ zones: Zone[]; version: number }>(
            "/admin/doh/cloudflare/zones",
            "POST",
            { api_token: current },
          );
          if (!active || request.current !== id) return;
          verifiedToken.current = current;
          setZones(result.zones);
          setZonesLoaded(true);
          setForm((old) =>
            old
              ? {
                  ...old,
                  zone_id: result.zones.some(
                    (z) => z.id === old.zone_id && z.status === "active",
                  )
                    ? old.zone_id
                    : "",
                }
              : old,
          );
        } catch (e) {
          if (active && request.current === id)
            setZonesError((e as Error).message);
        } finally {
          if (active && request.current === id) setLoading(false);
        }
      },
      current ? 700 : 0,
    );
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [token, form?.enabled, form?.has_key, reload]);
  const d = data.data;
  const selected = zones.find((z) => z.id === form?.zone_id);
  const previewZone =
    selected?.name || (form?.zone_id === d?.zone_id ? d?.zone_name : "");
  const preview =
    form && previewZone
      ? form.hostname.trim() === "@"
        ? previewZone
        : `${form.hostname.trim() || "doh"}.${previewZone}`
      : "";
  const provider = !form ? (
    <p className="muted">正在加载…</p>
  ) : !form.enabled ? (
    <section className="card">
      <p>请先在站点设置中启用内置私有 DoH。</p>
      <button className="secondary" onClick={() => navigate("/admin/settings")}>
        前往站点设置
      </button>
    </section>
  ) : (
    <section className="card settings-card doh-provider-card">
      <div className="doh-provider-heading">
        <Globe size={22} />
        <h2>Cloudflare</h2>
      </div>
      <form
        onSubmit={async (e) => {
          e.preventDefault();
          setError("");
          setMessage("");
          if (
            !zonesLoaded ||
            verifiedToken.current !== token.trim() ||
            !selected ||
            selected.status !== "active"
          ) {
            setError("请等待域名加载完成，并选择可用域名");
            return;
          }
          setBusy(true);
          try {
            const next = await api<DohSettings>(
              "/admin/doh/cloudflare",
              "PUT",
              {
                api_token: token.trim(),
                zone_id: form.zone_id,
                hostname: form.hostname,
                proxied: form.proxied,
                version: form.version,
              },
            );
            setForm(next);
            setToken("");
            data.refresh();
            dohChanged();
            setMessage("配置已保存，请继续完成服务接入。");
          } catch (e) {
            setError((e as Error).message);
          } finally {
            setBusy(false);
          }
        }}
      >
        <Field label="Cloudflare API 令牌">
          <input
            type="password"
            autoComplete="new-password"
            spellCheck={false}
            maxLength={4096}
            required={!form.has_key}
            placeholder={
              form.has_key
                ? "已保存，留空保留现有令牌"
                : "填写令牌后自动加载域名"
            }
            value={token}
            disabled={busy}
            onChange={(e) => {
              ++request.current;
              verifiedToken.current = null;
              setZonesLoaded(false);
              setZones([]);
              setToken(e.target.value);
              setForm({ ...form, zone_id: "" });
              setMessage("");
              setError("");
            }}
          />
        </Field>
        <p className="muted">
          使用 API Token，授予所选域名的 Zone Read 和 DNS Edit 权限。配置入口
          DNS 时将验证写入权限。
        </p>
        <div className="doh-zone-actions">
          <span className="muted" role="status">
            {loading
              ? "正在加载授权域名…"
              : zonesLoaded
                ? `已加载 ${zones.length} 个域名`
                : ""}
          </span>
          <button
            type="button"
            className="secondary"
            disabled={busy || loading || (!token.trim() && !form.has_key)}
            onClick={() => setReload((x) => x + 1)}
          >
            <RefreshCw size={16} />
            重新加载域名
          </button>
        </div>
        <Notice text={zonesError} />
        {zonesLoaded && !zones.length && (
          <p className="error-note">
            此令牌没有可读取的域名，请检查权限和资源范围。
          </p>
        )}
        <Field label="主域名">
          <select
            required
            value={form.zone_id}
            disabled={busy || loading || !zonesLoaded}
            onChange={(e) => setForm({ ...form, zone_id: e.target.value })}
          >
            <option value="">请选择授权域名</option>
            {zones.map((z) => (
              <option key={z.id} value={z.id} disabled={z.status !== "active"}>
                {z.name}
                {z.account ? ` · ${z.account}` : ""}
                {z.status !== "active" ? "（未激活）" : ""}
              </option>
            ))}
          </select>
        </Field>
        <Field label="DoH 主机名">
          <input
            required
            maxLength={253}
            value={form.hostname}
            disabled={busy}
            placeholder="doh"
            autoComplete="off"
            onChange={(e) => setForm({ ...form, hostname: e.target.value })}
          />
        </Field>
        <p className="muted">填写 doh 将使用 doh.主域名，根域名填写 @。</p>
        <Toggle
          label="启用 Cloudflare 代理"
          on={form.proxied}
          set={(proxied) => {
            if (!busy) setForm({ ...form, proxied });
          }}
        />
        {form.proxied && (
          <p className="muted">
            启用服务时需使用 Full (strict)，并对 DoH 请求跳过缓存和浏览器验证。
          </p>
        )}
        {preview && (
          <div className="doh-domain-preview">
            <span className="muted">DoH 域名</span>
            <strong>{preview.toLowerCase()}</strong>
            <span className="badge neutral">
              {form.resolver_ready ? "解析服务已接入" : "待检查 HTTPS"}
            </span>
          </div>
        )}
        <div className="row-actions">
          <button
            className="primary"
            disabled={
              busy ||
              loading ||
              !zonesLoaded ||
              !selected ||
              selected.status !== "active"
            }
          >
            {busy ? "验证并保存…" : "保存配置"}
          </button>
          <button
            type="button"
            className="secondary"
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              setError("");
              setMessage("");
              try {
                const next = await api<DohSettings>("/admin/doh");
                setForm(next);
                setToken("");
                setReload((x) => x + 1);
                data.refresh();
              } catch (e) {
                setError((e as Error).message);
              } finally {
                setBusy(false);
              }
            }}
          >
            重新读取配置
          </button>
        </div>
      </form>
    </section>
  );
  return (
    <>
      <PageHeading title="DNS 供应商" />
      <Notice text={error || data.error} />
      <Message text={message} good />
      {form?.enabled ? (
        <DohServicePanel
          provider={provider}
          revision={form.version}
          onSaved={(config) => {
            setForm((old) =>
              old
                ? {
                    ...old,
                    version: config.version,
                    resolver_ready: config.ready,
                    enabled: config.enabled,
                  }
                : old,
            );
            data.refresh();
          }}
        />
      ) : (
        provider
      )}
    </>
  );
}
