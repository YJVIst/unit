import { useEffect, useState } from "react";
import { api, Field, Notice, PageHeading, useRemote } from "../app-shared";
import { GeoDatabase } from "./geo-database";
import { Toggle } from "../network";
import { countryCodes } from "./country-codes";
type Config = {
  ua_allow: string[];
  ua_deny: string[];
  ip_allow: string[];
  ip_deny: string[];
  country_allow: string[];
  country_deny: string[];
  probe_protection: boolean;
  per_ip_minute: number;
  failed_per_ip_minute: number;
};
type Data = {
  config: Config;
  version: number;
};
const names = new Intl.DisplayNames(["zh-CN"], { type: "region" });
const countries = countryCodes.map((code) => ({
  code,
  name: names.of(code) || code,
}));
export function Regions({
  label,
  value,
  set,
}: {
  label: string;
  value: string[];
  set: (v: string[]) => void;
}) {
  const [query, Q] = useState("");
  return (
    <section className="subscription-region-picker">
      <h3>{label}</h3>
      <input
        aria-label={label + "搜索"}
        placeholder="搜索国家、地区或代码"
        value={query}
        onChange={(e) => Q(e.target.value)}
      />
      <div className="region-selected">
        {value.map((code) => (
          <button
            type="button"
            className="secondary"
            key={code}
            onClick={() => set(value.filter((v) => v !== code))}
          >
            {names.of(code) || code} · {code} ×
          </button>
        ))}
      </div>
      <div className="region-options">
        {countries
          .filter(
            (v) =>
              v.name.includes(query) || v.code.includes(query.toUpperCase()),
          )
          .map((v) => (
            <label key={v.code}>
              <input
                type="checkbox"
                checked={value.includes(v.code)}
                onChange={(e) =>
                  set(
                    e.target.checked
                      ? [...value, v.code]
                      : value.filter((c) => c !== v.code),
                  )
                }
              />
              <span>
                {v.name} · {v.code}
              </span>
            </label>
          ))}
      </div>
    </section>
  );
}
export function SubscriptionAccess() {
  const data = useRemote<Data>("/admin/subscription-access");
  const [f, F] = useState<Config | null>(null),
    [version, V] = useState(0),
    [busy, B] = useState(false),
    [error, E] = useState(""),
    [message, M] = useState("");
  const [text, T] = useState<Record<string, string>>({});
  useEffect(() => {
    if (data.data) {
      F(data.data.config);
      V(data.data.version);
      T(
        Object.fromEntries(
          ["ua_allow", "ua_deny", "ip_allow", "ip_deny"].map((k) => [
            k,
            (data.data!.config[k as keyof Config] as string[]).join("\n"),
          ]),
        ),
      );
    }
  }, [data.data]);
  if (!f) return <Notice text={data.error || "正在加载…"} />;
  return (
    <>
      <PageHeading title="订阅防火墙" />
      <section className="card settings-card subscription-access-card">
        <p className="muted">
          仅限制客户端拉取订阅。黑名单优先；启用的各类白名单均需满足。UA
          可以被伪造，不能代替订阅令牌。
        </p>
        <Notice text={error || data.error} />
        {message && <p role="status">{message}</p>}
        <form
          className="stack-form"
          onSubmit={async (e) => {
            e.preventDefault();
            B(true);
            E("");
            M("");
            try {
              const c = { ...f };
              for (const k of [
                "ua_allow",
                "ua_deny",
                "ip_allow",
                "ip_deny",
              ] as const)
                c[k] = (text[k] || "")
                  .split(/\r?\n/)
                  .map((v) => v.trim())
                  .filter(Boolean);
              await api("/admin/subscription-access", "PUT", {
                config: c,
                version,
              });
              M("订阅访问规则已保存");
              data.refresh();
            } catch (e) {
              E((e as Error).message);
            } finally {
              B(false);
            }
          }}
        >
          <div className="form-columns">
            {[
              ["ua_allow", "客户端 UA 白名单"],
              ["ua_deny", "客户端 UA 黑名单"],
              ["ip_allow", "来源 IP 白名单"],
              ["ip_deny", "来源 IP 黑名单"],
            ].map(([key, label]) => (
              <Field key={key} label={label}>
                <textarea
                  rows={4}
                  maxLength={40000}
                  value={text[key] || ""}
                  placeholder={
                    key.startsWith("ua")
                      ? "每行一条，按文本包含匹配，不区分大小写；留空不限制"
                      : "每行一个 IP 或 CIDR 网段，支持 IPv4 / IPv6"
                  }
                  onChange={(e) => T({ ...text, [key]: e.target.value })}
                />
              </Field>
            ))}
          </div>
          <Toggle
            label="防止恶意探测"
            on={f.probe_protection}
            set={(v) => F({ ...f, probe_protection: v })}
          />
          {f.probe_protection && (
            <div className="form-columns">
              <Field label="每个来源 IP 每分钟最多请求">
                <input
                  required
                  type="number"
                  min={10}
                  max={10000}
                  value={f.per_ip_minute}
                  onChange={(e) => F({ ...f, per_ip_minute: +e.target.value })}
                />
              </Field>
              <Field label="每分钟无效请求上限">
                <input
                  required
                  type="number"
                  min={3}
                  max={1000}
                  value={f.failed_per_ip_minute}
                  onChange={(e) =>
                    F({ ...f, failed_per_ip_minute: +e.target.value })
                  }
                />
              </Field>
            </div>
          )}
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
          <p className="muted">
            地区按 IP 归属识别，存在误差。无法识别地区的 IP
            不会通过地区白名单。反向代理需正确传递真实来源 IP。
          </p>
          <button className="primary align-end" disabled={busy}>
            {busy ? "处理中…" : "保存订阅规则"}
          </button>
        </form>
        <hr />
        <GeoDatabase
          busy={busy}
          updated={async () => {
            const v = await api<Data>("/admin/subscription-access");
            if (
              JSON.stringify(v.config) === JSON.stringify(data.data?.config)
            ) {
              V(v.version);
            } else {
              E("订阅规则已在其他页面更改，请重新进入本页后再保存");
            }
          }}
        />
      </section>
    </>
  );
}
