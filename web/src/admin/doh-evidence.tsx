import { useEffect, useState } from "react";
import { api, Notice, useRemote } from "../app-shared";
import { Modal } from "../network";
type Row = Record<string, any>;
const regions = new Intl.DisplayNames(["zh-CN"], { type: "region" });
export function IpDetails({
  ip,
  country,
  location,
}: {
  ip: string;
  country?: string | null;
  location?: {
    region?: string | null;
    city?: string | null;
    asn?: number | null;
    network_organization?: string | null;
  } | null;
}) {
  return (
    <span className="doh-ip-details">
      <span>{ip || "—"}</span>
      <small>
        {country
          ? [
              `${regions.of(country) || country} · ${country}`,
              ...Array.from(
                new Set([location?.region, location?.city].filter(Boolean)),
              ),
            ].join(" · ")
          : "未知地区"}
      </small>
      {(location?.asn || location?.network_organization) && (
        <small className="doh-network-details">
          {[
            location?.network_organization,
            location?.asn ? `AS${location.asn}` : null,
          ]
            .filter(Boolean)
            .join(" · ")}
        </small>
      )}
    </span>
  );
}
export const firewallReasons: Record<string, string> = {
  probe_credential: "密钥失败重试过频",
  probe_source: "无效密钥探测过频",
  probe_malformed: "畸形请求过频",
  ip_deny: "命中来源 IP 黑名单",
  ip_allow: "不在来源 IP 白名单",
  asn_deny: "命中 ASN 黑名单",
  asn_allow: "不在 ASN 白名单或无法识别 ASN",
  country_deny: "命中国家黑名单",
  country_allow: "不在国家白名单",
  country_unknown: "无法识别地区",
  ua_deny: "命中 UA 黑名单",
  ua_allow: "不在 UA 白名单",
  empty_ua: "空 UA 被拒绝",
  ua_length: "UA 过长",
};
const time = (v: string) =>
  new Intl.DateTimeFormat("zh-CN", {
    timeZone: "Asia/Hong_Kong",
    dateStyle: "short",
    timeStyle: "short",
  }).format(new Date(v));
export function DohEvidence({
  item,
  close,
  outcomes,
  scope = "doh",
}: {
  item: Row;
  close: () => void;
  outcomes: Record<string, string>;
  scope?: "doh" | "subscription";
}) {
  const base =
    scope === "subscription" ? "/admin/subscription-monitor" : "/admin/doh";
  const queryLabel = scope === "subscription" ? "格式与结果" : "查询与结果";
  const [dimension, D] = useState(
      item.kind === "distinct_agents"
        ? "ua"
        : item.kind === "distinct_networks"
          ? "network"
          : "ip",
    ),
    [page, P] = useState(1),
    [size, S] = useState(50),
    [search, Q] = useState(""),
    [filter, F] = useState(""),
    [version, V] = useState<number | null>(null);
  const params = new URLSearchParams({
    dimension,
    page: String(page),
    limit: String(size),
    search: filter,
  });
  if (version !== null) params.set("version", String(version));
  const data = useRemote<{
    alert: Row;
    items: Row[];
    total: number;
    has_more: boolean;
    geo_ready: boolean;
  }>(`${base}/alerts/${item.id}/evidence?${params}`);
  useEffect(() => {
    if (data.data && version === null) V(data.data.alert.version);
  }, [data.data, version]);
  const [reloadBusy, RB] = useState(false),
    [reloadError, RE] = useState("");
  async function reload() {
    RB(true);
    RE("");
    try {
      const q = new URLSearchParams(params);
      q.delete("version");
      q.set("page", "1");
      const fresh = await api<{ alert: Row }>(
        `${base}/alerts/${item.id}/evidence?${q}`,
      );
      V(fresh.alert.version);
      P(1);
      data.refresh();
    } catch (e) {
      RE((e as Error).message);
    } finally {
      RB(false);
    }
  }
  const alert = data.data?.alert,
    ready = !!alert?.evidence_at;
  return (
    <Modal title="告警证据详情" close={close}>
      <div className="doh-evidence">
        <p>
          <strong>{alert?.rule_name || item.rule_name}</strong> ·{" "}
          {alert?.user_name || item.user_name || "已删除用户"}
        </p>
        <p className="muted doh-break">{alert?.email || item.email}</p>
        <Notice text={reloadError || data.error} />
        {ready && (
          <>
            <div className="doh-evidence-summary">
              <span>
                观测值 {alert?.value} / 阈值 {alert?.threshold}
              </span>
              <span>快照 {time(alert!.evidence_at)} · HKT</span>
              <span>统计起点 {time(alert!.evidence_from)} · HKT</span>
            </div>
            <p className="muted">同类证据合并计数，分页展示全部记录。</p>
          </>
        )}
        <form
          onSubmit={(e) => {
            e.preventDefault();
            F(search);
            P(1);
          }}
          className="doh-evidence-filters"
        >
          <label>
            证据类型
            <select
              aria-label="证据类型"
              value={dimension}
              onChange={(e) => {
                D(e.target.value);
                P(1);
                Q("");
                F("");
              }}
            >
              <option value="ip">来源 IP</option>
              <option value="network">来源网段</option>
              <option value="ua">客户端 UA</option>
              <option value="query">{queryLabel}</option>
            </select>
          </label>
          <label>
            筛选证据
            <input
              aria-label="筛选证据"
              value={search}
              maxLength={256}
              onChange={(e) => Q(e.target.value)}
            />
          </label>
          <button className="primary" disabled={data.loading}>
            筛选
          </button>
          <button
            type="button"
            className="secondary"
            onClick={() => {
              Q("");
              F("");
              P(1);
            }}
          >
            清空筛选
          </button>
          <button
            type="button"
            className="secondary"
            disabled={data.loading || reloadBusy}
            onClick={reload}
          >
            重新载入证据
          </button>
        </form>
        {!data.loading && !data.error && !ready && (
          <p className="empty">
            此历史告警未保存证据快照，后续再次触发时将记录证据。
          </p>
        )}
        {ready && !data.error && (
          <>
            <div className="doh-evidence-table">
              <table>
                <thead>
                  <tr>
                    <th>
                      {dimension === "ip"
                        ? "来源 IP / 归属地"
                        : dimension === "network"
                          ? "来源网段"
                          : dimension === "ua"
                            ? "客户端 UA"
                            : queryLabel}
                    </th>
                    <th>请求次数</th>
                    <th>首次 / 最后访问 · HKT</th>
                  </tr>
                </thead>
                <tbody>
                  {!data.loading &&
                    data.data?.items.map((r, i) => (
                      <tr key={i}>
                        <td className="doh-break">
                          {dimension === "ip" ? (
                            <IpDetails
                              ip={r.value}
                              country={r.country}
                              location={r.location}
                            />
                          ) : dimension === "query" ? (
                            <>
                              {r.value || "—"}
                              <small>
                                {(scope === "subscription"
                                  ? r.method
                                  : r.qtype) || "—"}{" "}
                                · {outcomes[r.outcome] || r.outcome}
                              </small>
                            </>
                          ) : (
                            r.value || (dimension === "ua" ? "（空 UA）" : "—")
                          )}
                        </td>
                        <td>{r.hits}</td>
                        <td>
                          {time(r.first_seen)}
                          <small>{time(r.last_seen)}</small>
                        </td>
                      </tr>
                    ))}
                </tbody>
              </table>
            </div>
            {data.loading ? (
              <p className="empty">正在加载…</p>
            ) : (
              !data.data?.items.length && (
                <p className="empty">没有符合条件的证据</p>
              )
            )}
            <div className="doh-log-pager">
              <span>
                共 {data.data?.total ?? 0} 项 · 第 {page} 页
              </span>
              <div className="row-actions">
                <select
                  aria-label="证据每页数量"
                  value={size}
                  disabled={data.loading}
                  onChange={(e) => {
                    S(+e.target.value);
                    P(1);
                  }}
                >
                  {[20, 50, 100, 200, 500].map((n) => (
                    <option key={n} value={n}>
                      {n} 条 / 页
                    </option>
                  ))}
                </select>
                <button
                  className="secondary"
                  disabled={page === 1 || data.loading}
                  onClick={() => P(page - 1)}
                >
                  上一页
                </button>
                <button
                  className="secondary"
                  disabled={!data.data?.has_more || data.loading}
                  onClick={() => P(page + 1)}
                >
                  下一页
                </button>
              </div>
            </div>
          </>
        )}
        <div className="row-actions">
          <button className="secondary" onClick={close}>
            关闭详情
          </button>
        </div>
      </div>
    </Modal>
  );
}
