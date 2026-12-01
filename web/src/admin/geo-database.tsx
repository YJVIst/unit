import { useEffect, useState } from "react";
import { api, Field, Notice, useRemote } from "../app-shared";
type Data = {
  provider: string;
  account_id: string;
  has_key: boolean;
  version: number;
  ready: boolean;
  source: string;
  updated_at: string | null;
  build_epoch: number | null;
  bytes: number | null;
  asn_ready: boolean;
  asn_bytes: number | null;
  asn_updated_at: string | null;
};
export function GeoDatabase({
  updated,
  busy: parentBusy = false,
}: {
  updated?: () => Promise<void>;
  busy?: boolean;
}) {
  const remote = useRemote<Data>("/admin/subscription-access/geoip/settings");
  const [saved, S] = useState<Data | null>(null),
    [provider, P] = useState("dbip"),
    [account, A] = useState(""),
    [key, K] = useState(""),
    [busy, B] = useState(false),
    [error, E] = useState(""),
    [message, M] = useState("");
  function apply(v: Data) {
    S(v);
    P(v.provider);
    A(v.account_id);
    K("");
  }
  useEffect(() => {
    if (remote.data) apply(remote.data);
  }, [remote.data]);
  const dirty =
    !!saved &&
    (provider !== saved.provider || account !== saved.account_id || !!key);
  async function reload() {
    B(true);
    E("");
    M("");
    try {
      apply(await api<Data>("/admin/subscription-access/geoip/settings"));
    } catch (e) {
      E((e as Error).message);
    } finally {
      B(false);
    }
  }
  if (!saved) return <Notice text={remote.error || "正在加载地区数据库…"} />;
  return (
    <div className="stack-form geo-database">
      <h2>IP 地区数据库</h2>
      <Notice text={error} />
      {message && <p role="status">{message}</p>}
      <p className="muted">
        {saved.ready ? `已安装：${saved.source}` : "尚未安装地区数据库"}
      </p>
      {saved.updated_at && (
        <p className="muted">
          更新于{" "}
          {new Intl.DateTimeFormat("zh-CN", {
            timeZone: "Asia/Hong_Kong",
            dateStyle: "medium",
            timeStyle: "short",
          }).format(new Date(saved.updated_at))}{" "}
          · HKT
          {saved.bytes ? ` · ${(saved.bytes / 1048576).toFixed(1)} MiB` : ""}
        </p>
      )}
      {saved.asn_ready ? (
        <p className="muted">
          已安装：MaxMind GeoLite ASN
          {saved.asn_bytes
            ? ` · ${(saved.asn_bytes / 1048576).toFixed(1)} MiB`
            : ""}
          {saved.asn_updated_at
            ? ` · 更新于 ${new Intl.DateTimeFormat("zh-CN", { timeZone: "Asia/Hong_Kong", dateStyle: "medium", timeStyle: "short" }).format(new Date(saved.asn_updated_at))} HKT`
            : ""}
        </p>
      ) : (
        <p className="muted">
          ASN 数据库尚未安装；选择 MaxMind 后下载可同时安装城市库与 ASN 库。
        </p>
      )}
      <form
        className="stack-form"
        onSubmit={async (e) => {
          e.preventDefault();
          if (busy || parentBusy) return;
          B(true);
          E("");
          M("");
          try {
            const v = await api<Data>(
              "/admin/subscription-access/geoip/settings",
              "PUT",
              {
                provider,
                account_id: account.trim(),
                license_key: key.trim(),
                version: saved.version,
              },
            );
            apply(v);
            M("数据源配置已保存，点击下载 / 更新免费地区库使其生效");
          } catch (e) {
            E((e as Error).message);
          } finally {
            B(false);
          }
        }}
      >
        <fieldset disabled={busy || parentBusy} className="doh-firewall-fields">
          <Field label="地区数据源">
            <select
              aria-label="地区数据源"
              value={provider}
              onChange={(e) => P(e.target.value)}
            >
              <option value="dbip">DB-IP Lite · 国家</option>
              <option value="maxmind">
                MaxMind GeoLite · 国家 / 省市 / ASN
              </option>
            </select>
          </Field>
          {provider === "maxmind" && (
            <>
              <div className="form-columns">
                <Field label="MaxMind 账户 ID">
                  <input
                    aria-label="MaxMind 账户 ID"
                    required
                    inputMode="numeric"
                    pattern="[0-9]{1,20}"
                    maxLength={20}
                    value={account}
                    onChange={(e) => A(e.target.value)}
                    autoComplete="off"
                  />
                </Field>
                <Field label="MaxMind 许可密钥">
                  <input
                    aria-label="MaxMind 许可密钥"
                    type="password"
                    required={
                      !saved.has_key || account.trim() !== saved.account_id
                    }
                    maxLength={256}
                    value={key}
                    onChange={(e) => K(e.target.value)}
                    autoComplete="new-password"
                    placeholder={
                      saved.has_key
                        ? "已保存，留空保持原密钥"
                        : "填写 License Key"
                    }
                  />
                </Field>
              </div>
              <p className="muted">
                共用于订阅管理与 DoH。下载时同时更新城市库与 ASN
                库，网络组织名称使用 ASN 数据库结果。
              </p>
              <p className="muted">
                GeoLite 数据由{" "}
                <a
                  href="https://www.maxmind.com"
                  target="_blank"
                  rel="noreferrer"
                >
                  MaxMind
                </a>{" "}
                提供，包含{" "}
                <a
                  href="https://www.geonames.org"
                  target="_blank"
                  rel="noreferrer"
                >
                  GeoNames
                </a>{" "}
                数据。
              </p>
            </>
          )}
          <div className="row-actions">
            <button className="primary" disabled={!dirty}>
              保存数据源
            </button>
            <button
              type="button"
              className="secondary"
              onClick={() => {
                apply(saved);
                E("");
                M("");
              }}
              disabled={!dirty}
            >
              取消数据源修改
            </button>
            <button type="button" className="secondary" onClick={reload}>
              重新载入数据源
            </button>
          </div>
        </fieldset>
      </form>
      <div className="row-actions">
        <button
          className="secondary"
          disabled={busy || parentBusy || dirty}
          onClick={async () => {
            B(true);
            E("");
            M("");
            try {
              await api(
                "/admin/subscription-access/geoip/download",
                "POST",
                {},
              );
              S(await api<Data>("/admin/subscription-access/geoip/settings"));
              if (updated) await updated();
              M("地区数据库已更新");
            } catch (e) {
              E((e as Error).message);
            } finally {
              B(false);
            }
          }}
        >
          {busy ? "处理中…" : "下载 / 更新免费地区库"}
        </button>
      </div>
      {dirty && <p className="muted">请先保存数据源配置，再下载数据库。</p>}
    </div>
  );
}
