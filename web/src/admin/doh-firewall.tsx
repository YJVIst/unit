import { useEffect, useState } from "react";
import { api, Field, Notice, PageHeading, useRemote } from "../app-shared";
import { Message, Toggle } from "../network";
import { GeoDatabase } from "./geo-database";
import { Regions } from "./subscription-access";
type Config = {
  enabled: boolean;
  probe_protection: boolean;
  ua_allow: string[];
  ua_deny: string[];
  country_allow: string[];
  ip_allow: string[];
  ip_deny: string[];
  asn_allow: string[];
  asn_deny: string[];
  country_deny: string[];
  empty_ua: string;
  deny_unknown_country: boolean;
};
type Data = {
  config: Config;
  version: number;
  geo: {
    ready: boolean;
    updated_at: string | null;
    source: string;
    asn_ready: boolean;
  };
};
export function DohFirewallPage() {
  const initial = useRemote<Data>("/admin/doh/firewall");
  const [saved, S] = useState<Data | null>(null),
    [f, F] = useState<Config | null>(null),
    [ua, U] = useState({ allow: "", deny: "" }),
    [networkText, NT] = useState<Record<string, string>>({}),
    [busy, B] = useState(false),
    [message, M] = useState(""),
    [error, E] = useState("");
  function apply(v: Data) {
    S(v);
    F(v.config);
    NT(
      Object.fromEntries(
        ["ip_allow", "ip_deny", "asn_allow", "asn_deny"].map((k) => [
          k,
          ((v.config[k as keyof Config] as string[]) || []).join("\n"),
        ]),
      ),
    );
    U({
      allow: v.config.ua_allow.join("\n"),
      deny: v.config.ua_deny.join("\n"),
    });
  }
  useEffect(() => {
    if (initial.data) apply(initial.data);
  }, [initial.data]);
  async function reload() {
    B(true);
    E("");
    M("");
    try {
      apply(await api<Data>("/admin/doh/firewall"));
    } catch (e) {
      E((e as Error).message);
    } finally {
      B(false);
    }
  }
  if (!f || !saved) return <Notice text={initial.error || "正在加载…"} />;
  return (
    <>
      <PageHeading title="DoH 防火墙" />
      <Notice text={error} />
      <Message text={message} good />
      <section className="card settings-card doh-firewall-card">
        <form
          className="stack-form"
          onSubmit={async (e) => {
            e.preventDefault();
            if (busy) return;
            B(true);
            E("");
            M("");
            try {
              const lines = (text: string) =>
                text
                  .split(/\r?\n/)
                  .map((x) => x.trim())
                  .filter(Boolean);
              const v = await api<Data>("/admin/doh/firewall", "PUT", {
                version: saved.version,
                config: {
                  ...f,
                  ip_allow: lines(networkText.ip_allow || ""),
                  ip_deny: lines(networkText.ip_deny || ""),
                  asn_allow: lines(networkText.asn_allow || ""),
                  asn_deny: lines(networkText.asn_deny || ""),
                  ua_allow: lines(ua.allow),
                  ua_deny: lines(ua.deny),
                },
              });
              apply(v);
              M("DoH 防火墙规则已保存");
            } catch (e) {
              E((e as Error).message);
            } finally {
              B(false);
            }
          }}
        >
          <fieldset disabled={busy} className="doh-firewall-fields">
            <Toggle
              label="启用 DoH 防火墙"
              on={f.enabled}
              set={(v) => F({ ...f, enabled: v })}
            />
            <p className="muted">
              仅限制 DoH 解析请求。黑名单优先；IP、国家、ASN 与 UA
              白名单需同时满足。停用时保留规则。
            </p>
            <Toggle
              label="防止恶意探测"
              on={f.probe_protection}
              set={(v) => F({ ...f, probe_protection: v })}
              hint="限制无效密钥探测和异常重试；随 DoH 防火墙总开关生效。"
            />
            <div className="form-columns">
              {[
                ["ip_allow", "来源 IP 白名单"],
                ["ip_deny", "来源 IP 黑名单"],
              ].map(([key, label]) => (
                <Field key={key} label={label}>
                  <textarea
                    aria-label={label}
                    rows={4}
                    maxLength={65000}
                    value={networkText[key] || ""}
                    onChange={(e) =>
                      NT({ ...networkText, [key]: e.target.value })
                    }
                    placeholder="每行一个 IPv4、IPv6 或 CIDR 网段；留空不限制"
                  />
                </Field>
              ))}
            </div>
            <div className="form-columns">
              <Regions
                label="国家 / 地区白名单"
                value={f.country_allow}
                set={(v) => F({ ...f, country_allow: v })}
              />
              <Regions
                label="国家 / 地区黑名单"
                value={f.country_deny}
                set={(v) => F({ ...f, country_deny: v })}
              />
            </div>
            <Toggle
              label="拒绝无法识别地区的 IP"
              on={f.deny_unknown_country}
              set={(v) => F({ ...f, deny_unknown_country: v })}
            />
            <p className="muted">
              使用订阅管理的同一地区库；地区白名单始终拒绝无法识别地区的 IP。
            </p>
            <div className="form-columns">
              {[
                ["asn_allow", "ASN 白名单"],
                ["asn_deny", "ASN 黑名单"],
              ].map(([key, label]) => (
                <Field key={key} label={label}>
                  <textarea
                    aria-label={label}
                    rows={4}
                    maxLength={33000}
                    value={networkText[key] || ""}
                    onChange={(e) =>
                      NT({ ...networkText, [key]: e.target.value })
                    }
                    placeholder="每行一个 ASN，如 AS13335 或 13335；留空不限制"
                  />
                </Field>
              ))}
            </div>
            <p className="muted">
              ASN 白名单拒绝无法识别 ASN 的来源。空 UA 放行仍需满足 IP、国家与
              ASN 规则。
            </p>
            <hr />
            <div className="form-columns">
              <Field label="客户端 UA 白名单">
                <textarea
                  aria-label="客户端 UA 白名单"
                  rows={4}
                  maxLength={13000}
                  value={ua.allow}
                  onChange={(e) => U({ ...ua, allow: e.target.value })}
                  placeholder="每行一条，包含匹配，不区分大小写；留空不限制"
                />
              </Field>
              <Field label="客户端 UA 黑名单">
                <textarea
                  aria-label="客户端 UA 黑名单"
                  rows={4}
                  maxLength={13000}
                  value={ua.deny}
                  onChange={(e) => U({ ...ua, deny: e.target.value })}
                  placeholder="每行一条，包含匹配，不区分大小写；留空不限制"
                />
              </Field>
            </div>
            <Field label="空 UA 请求">
              <select
                aria-label="空 UA 请求"
                value={f.empty_ua}
                onChange={(e) => F({ ...f, empty_ua: e.target.value })}
              >
                <option value="rules">按 UA 名单判断</option>
                <option value="allow">
                  允许空 UA（仍检查 IP / 国家 / ASN）
                </option>
                <option value="deny">拒绝空 UA</option>
              </select>
            </Field>
            <p className="muted">
              部分客户端发送空 UA；UA 可被伪造，不能替代用户密钥。
            </p>
            <div className="row-actions">
              <button className="primary" disabled={busy}>
                {busy ? "处理中…" : "保存防火墙"}
              </button>
              <button
                type="button"
                className="secondary"
                onClick={() => {
                  apply(saved);
                  E("");
                  M("");
                }}
              >
                取消修改
              </button>
              <button type="button" className="secondary" onClick={reload}>
                重新载入
              </button>
            </div>
          </fieldset>
        </form>
      </section>
      <section className="card settings-card">
        <GeoDatabase
          busy={busy}
          updated={async () => {
            const v = await api<Data>("/admin/doh/firewall");
            S((prev) => (prev ? { ...prev, geo: v.geo } : prev));
          }}
        />
      </section>
    </>
  );
}
