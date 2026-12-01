import { useEffect, useState, type ReactNode } from "react";
import { DohDeployment } from "./doh-deployment";
import { api, Field, Notice, PageHeading, useRemote } from "../app-shared";
import { Toggle, Message, Modal } from "../network";

type Config = {
  enabled: boolean;
  ready: boolean;
  all_plans: boolean;
  plan_ids: number[];
  version: number;
  address: string;
  dns_name: string;
};
type Service = {
  config: Config;
  plans: { id: number; name: string; enabled: boolean }[];
  authorized_users: number;
};
export function DohServicePanel({
  provider,
  revision,
  onSaved,
}: {
  provider: ReactNode;
  revision: number;
  onSaved: (config: Config) => void;
}) {
  const [remote, setRemote] = useState(false);
  const data = useRemote<Service>("/admin/doh/service");
  const [form, F] = useState<Config | null>(null);
  const [error, E] = useState(""),
    [message, M] = useState(""),
    [busy, B] = useState(false);
  useEffect(() => {
    if (data.data && !form) F(data.data.config);
  }, [data.data, form]);
  useEffect(() => {
    if (!form || revision === form.version) return;
    let active = true;
    api<Service>("/admin/doh/service")
      .then((next) => {
        if (!active) return;
        F((old) =>
          old
            ? {
                ...old,
                version: next.config.version,
                enabled: next.config.enabled,
                ready: next.config.ready,
                dns_name: next.config.dns_name,
              }
            : next.config,
        );
        onSaved(next.config);
        data.refresh();
      })
      .catch((e) => {
        if (active) E((e as Error).message);
      });
    return () => {
      active = false;
    };
  }, [revision, form?.version]);
  async function action(path: string, body: unknown, method = "POST") {
    B(true);
    E("");
    M("");
    try {
      const next = await api<Service>(path, method, body);
      F(next.config);
      data.refresh();
      onSaved(next.config);
      window.dispatchEvent(new Event("astriva:doh-settings"));
      M(
        path.endsWith("/activate")
          ? "HTTPS 检查通过，解析服务已接入订阅。"
          : path.endsWith("/dns")
            ? "入口 DNS 已配置，请配置此域名的 HTTPS 后检查并启用。"
            : "设置已保存。",
      );
    } catch (e) {
      E((e as Error).message);
    } finally {
      B(false);
    }
  }
  return (
    <>
      <Notice text={error || data.error} />
      <Message text={message} good />
      <div className="doh-provider-layout">
        <div className="doh-service-stack">
          {provider}
          {form && data.data && (
            <section className="card settings-card doh-provider-card">
              <h2>订阅授权</h2>
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  action(
                    "/admin/doh/service",
                    {
                      all_plans: form.all_plans,
                      plan_ids: form.plan_ids,
                      version: form.version,
                    },
                    "PUT",
                  );
                }}
              >
                <Field label="适用套餐">
                  <select
                    aria-label="适用套餐"
                    value={form.all_plans ? "all" : "selected"}
                    disabled={busy}
                    onChange={(e) =>
                      F({ ...form, all_plans: e.target.value === "all" })
                    }
                  >
                    <option value="all">全部套餐</option>
                    <option value="selected">指定套餐</option>
                  </select>
                </Field>
                {!form.all_plans && (
                  <div className="doh-plan-list">
                    {data.data.plans.map((p) => (
                      <label key={p.id}>
                        <input
                          type="checkbox"
                          checked={form.plan_ids.includes(p.id)}
                          disabled={busy}
                          onChange={(e) =>
                            F({
                              ...form,
                              plan_ids: e.target.checked
                                ? [...form.plan_ids, p.id]
                                : form.plan_ids.filter((id) => id !== p.id),
                            })
                          }
                        />
                        <span>
                          {p.name}
                          {!p.enabled ? "（停用）" : ""}
                        </span>
                      </label>
                    ))}
                  </div>
                )}
                <p className="muted">
                  每位有效用户使用独立密钥；仅可解析套餐内节点。撤销、到期、流量耗尽或重置订阅后，旧授权失效。客户端已缓存的
                  DNS 与已建立的连接不受 DNS 撤销影响。
                </p>
                <button className="primary" disabled={busy}>
                  保存授权范围
                </button>
              </form>
            </section>
          )}
        </div>
        <div className="doh-service-stack">
          {form && data.data && (
            <>
              <section className="card settings-card doh-provider-card">
                <h2>服务接入</h2>
                <p>
                  状态：
                  <span
                    className={
                      "badge " +
                      (form.enabled && form.ready ? "good" : "neutral")
                    }
                  >
                    {!form.enabled
                      ? "已关闭"
                      : form.ready
                        ? "已启用"
                        : "待接入"}
                  </span>
                </p>
                <p className="muted">
                  当前有效授权用户：{data.data.authorized_users}
                </p>
                <div className="row-actions">
                  <button
                    className="secondary"
                    disabled={busy}
                    onClick={async () => {
                      try {
                        const v = await api<Service>("/admin/doh/service");
                        F(v.config);
                        onSaved(v.config);
                        data.refresh();
                        E("");
                      } catch (e) {
                        E((e as Error).message);
                      }
                    }}
                  >
                    刷新状态
                  </button>
                </div>
              </section>
              <DohDeployment
                onChange={(value, saved) => {
                  setRemote(value);
                  if (saved)
                    api<Service>("/admin/doh/service")
                      .then((next) => {
                        F((old) =>
                          old
                            ? {
                                ...old,
                                version: next.config.version,
                                address: next.config.address,
                                dns_name: next.config.dns_name,
                                ready: next.config.ready,
                                enabled: next.config.enabled,
                              }
                            : next.config,
                        );
                        onSaved(next.config);
                        data.refresh();
                      })
                      .catch((e) => E((e as Error).message));
                }}
              />
            </>
          )}
        </div>
      </div>
    </>
  );
}
type Zone = { id: number; name: string; enabled: boolean; version: number };
type Record = {
  id: number;
  zone_id: number;
  name: string;
  record_type: string;
  value: string;
  ttl: number;
  enabled: boolean;
  version: number;
};
function DohRecordForm({
  zones,
  record,
  onSaved,
  close,
}: {
  zones: Zone[];
  record?: Record;
  onSaved: () => void;
  close?: () => void;
}) {
  const [form, F] = useState<Omit<Record, "id">>(
    () =>
      record ?? {
        zone_id: 0,
        name: "",
        record_type: "A",
        value: "",
        ttl: 60,
        enabled: true,
        version: 0,
      },
  );
  const [busy, B] = useState(false),
    [error, E] = useState("");
  const selectedZone = zones.find((z) => z.id === form.zone_id);
  const hostname = form.name.trim().toLowerCase();
  const fullName =
    selectedZone && hostname
      ? hostname === "@"
        ? selectedZone.name
        : `${hostname}.${selectedZone.name}`
      : "";
  const content = (
    <form
      className="stack-form"
      onSubmit={async (e) => {
        e.preventDefault();
        if (busy) return;
        B(true);
        E("");
        try {
          if (!fullName) throw new Error("请选择所属区域并填写主机名。");
          const { zone_id, record_type, value, ttl, enabled, version } = form;
          await api(
            "/admin/doh/records" + (record ? "/" + record.id : ""),
            record ? "PUT" : "POST",
            {
              zone_id,
              name: fullName,
              record_type,
              value,
              ttl,
              enabled,
              version,
            },
          );
          if (!record) F({ ...form, name: "", value: "", version: 0 });
          onSaved();
        } catch (e) {
          E((e as Error).message);
        } finally {
          B(false);
        }
      }}
    >
      <Notice text={error} />
      <div className="doh-record-fields">
        <Field label="所属区域">
          <select
            aria-label="所属区域"
            required
            value={form.zone_id || ""}
            disabled={busy}
            onChange={(e) => F({ ...form, zone_id: Number(e.target.value) })}
          >
            <option value="">请选择</option>
            {zones.map((z) => (
              <option key={z.id} value={z.id}>
                {z.name}
              </option>
            ))}
          </select>
        </Field>
        <Field label="主机名">
          <input
            required
            value={form.name}
            disabled={busy}
            placeholder="例如 hk，@ 表示区域根域名"
            maxLength={253}
            onChange={(e) => F({ ...form, name: e.target.value })}
          />
        </Field>
        <Field label="记录类型">
          <select
            aria-label="记录类型"
            value={form.record_type}
            disabled={busy}
            onChange={(e) => F({ ...form, record_type: e.target.value })}
          >
            <option>A</option>
            <option>AAAA</option>
          </select>
        </Field>
        <Field label="IP 地址">
          <input
            required
            value={form.value}
            disabled={busy}
            onChange={(e) => F({ ...form, value: e.target.value })}
          />
        </Field>
        <Field label="TTL（秒）">
          <input
            required
            type="number"
            min="15"
            max="300"
            value={form.ttl}
            disabled={busy}
            onChange={(e) => F({ ...form, ttl: Number(e.target.value) })}
          />
        </Field>
      </div>
      {fullName && (
        <p className="muted doh-record-preview">完整域名：{fullName}</p>
      )}
      <Toggle
        label="启用记录"
        on={form.enabled}
        set={(enabled) => !busy && F({ ...form, enabled })}
      />
      <p className="muted">
        域名需与节点管理中的连接地址一致，并绑定用户套餐，才能返回此记录。
      </p>

      <div className="row-actions">
        <button className="primary" disabled={busy}>
          {busy ? "保存中…" : "保存记录"}
        </button>
        {record && (
          <button
            type="button"
            className="secondary"
            disabled={busy}
            onClick={close}
          >
            取消
          </button>
        )}
      </div>
    </form>
  );
  return record ? (
    <Modal title="编辑记录" close={() => !busy && close?.()}>
      {content}
    </Modal>
  ) : (
    content
  );
}

export function DohRecordsPage() {
  const zones = useRemote<{ items: Zone[] }>("/admin/doh/zones"),
    records = useRemote<{ items: Record[] }>("/admin/doh/records");
  const [zone, Z] = useState("");
  const [editing, edit] = useState<Record | null>(null);
  const [deletingZone, setDeletingZone] = useState<Zone | null>(null);
  const [deleteBusy, setDeleteBusy] = useState(false),
    [deleteError, setDeleteError] = useState("");
  const [error, E] = useState(""),
    [message, M] = useState(""),
    [busy, B] = useState(false),
    [filter, S] = useState("");
  async function run(fn: () => Promise<unknown>, message: string) {
    if (busy) return;
    B(true);
    E("");
    M("");
    try {
      await fn();
      zones.refresh();
      records.refresh();
      M(message);
    } catch (e) {
      E((e as Error).message);
    } finally {
      B(false);
    }
  }
  return (
    <>
      <PageHeading title="私有解析记录" />
      <Notice text={error || zones.error || records.error} />
      <Message text={message} good />
      <section className="card settings-card">
        <h2>私有区域</h2>
        <form
          className="doh-zone-form"
          onSubmit={(e) => {
            e.preventDefault();
            run(async () => {
              await api("/admin/doh/zones", "POST", {
                name: zone,
                enabled: true,
              });
              Z("");
            }, "区域已添加");
          }}
        >
          <Field label="区域域名">
            <input
              required
              placeholder="nodes.example.com"
              value={zone}
              onChange={(e) => Z(e.target.value)}
              disabled={busy || zones.loading || records.loading}
            />
          </Field>
          <button
            className="primary"
            disabled={busy || zones.loading || records.loading}
          >
            添加区域
          </button>
        </form>
        <div className="doh-zone-list">
          {zones.data?.items.map((z) => (
            <div key={z.id}>
              <strong>{z.name}</strong>
              <div className="doh-zone-toggle">
                <span>启用</span>
                <button
                  type="button"
                  role="switch"
                  aria-label={`启用 ${z.name}`}
                  aria-checked={z.enabled}
                  className={"toggle " + (z.enabled ? "on" : "")}
                  disabled={busy || zones.loading || records.loading}
                  onClick={() =>
                    run(
                      () =>
                        api("/admin/doh/zones/" + z.id, "PUT", {
                          enabled: !z.enabled,
                          version: z.version,
                        }),
                      "区域状态已更新",
                    )
                  }
                >
                  <span />
                </button>
              </div>
              <button
                type="button"
                className="danger"
                disabled={busy || zones.loading || records.loading}
                onClick={() => {
                  setDeleteError("");
                  setDeletingZone(z);
                }}
              >
                删除
              </button>
            </div>
          ))}
        </div>
        <p className="muted">停用区域仍保留边界，其查询不会转发给公共 DNS。</p>
      </section>
      <section className="card settings-card">
        <h2>添加记录</h2>
        <DohRecordForm
          zones={zones.data?.items ?? []}
          onSaved={() => {
            records.refresh();
            M("记录已保存");
          }}
        />
      </section>
      <section className="card">
        <Field label="筛选记录">
          <input
            value={filter}
            onChange={(e) => S(e.target.value)}
            placeholder="域名或 IP"
          />
        </Field>
        <div className="doh-record-table">
          <table>
            <thead>
              <tr>
                <th>域名</th>
                <th>类型</th>
                <th>IP 地址</th>
                <th>TTL</th>
                <th>状态</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {records.data?.items
                .filter(
                  (r) => !filter || (r.name + " " + r.value).includes(filter),
                )
                .map((r) => (
                  <tr key={r.id}>
                    <td>{r.name}</td>
                    <td>{r.record_type}</td>
                    <td>{r.value}</td>
                    <td>{r.ttl}</td>
                    <td>
                      <span
                        className={"badge " + (r.enabled ? "good" : "danger")}
                      >
                        {r.enabled ? "启用" : "停用"}
                      </span>
                    </td>
                    <td>
                      <div className="row-actions">
                        <button
                          className="secondary"
                          disabled={busy || zones.loading || records.loading}
                          onClick={() => {
                            const zone = zones.data?.items.find(
                              (z) => z.id === r.zone_id,
                            );
                            if (!zone) {
                              E("区域信息尚未加载，请刷新后重试。");
                              return;
                            }
                            edit({
                              ...r,
                              name:
                                r.name === zone.name
                                  ? "@"
                                  : r.name.slice(0, -(zone.name.length + 1)),
                            });
                          }}
                        >
                          编辑
                        </button>
                        <button
                          className="danger"
                          disabled={busy || zones.loading || records.loading}
                          onClick={() => {
                            if (confirm("删除此私有解析记录？"))
                              run(
                                () =>
                                  api("/admin/doh/records/" + r.id, "DELETE"),
                                "记录已删除",
                              );
                          }}
                        >
                          删除
                        </button>
                      </div>
                    </td>
                  </tr>
                ))}
            </tbody>
          </table>
        </div>
      </section>
      {editing && (
        <DohRecordForm
          key={editing.id}
          zones={zones.data?.items ?? []}
          record={editing}
          close={() => edit(null)}
          onSaved={() => {
            edit(null);
            records.refresh();
            M("记录已保存");
          }}
        />
      )}
      {deletingZone && (
        <Modal
          title="删除私有区域"
          close={() => !deleteBusy && setDeletingZone(null)}
        >
          <form
            className="stack-form"
            onSubmit={async (e) => {
              e.preventDefault();
              if (deleteBusy) return;
              setDeleteBusy(true);
              setDeleteError("");
              try {
                await api("/admin/doh/zones/" + deletingZone.id, "DELETE", {
                  version: deletingZone.version,
                });
                setDeletingZone(null);
                zones.refresh();
                M("区域已删除");
              } catch (e) {
                setDeleteError((e as Error).message);
              } finally {
                setDeleteBusy(false);
              }
            }}
          >
            <p className="doh-record-preview">确认删除 {deletingZone.name}？</p>
            <p className="muted">
              仅可删除没有解析记录的区域。删除后不再保留该区域的私有解析边界。
            </p>
            <Notice text={deleteError} />
            <div className="row-actions">
              <button className="danger" disabled={deleteBusy}>
                {deleteBusy ? "删除中…" : "确认删除"}
              </button>
              <button
                type="button"
                className="secondary"
                disabled={deleteBusy}
                onClick={() => setDeletingZone(null)}
              >
                取消
              </button>
            </div>
          </form>
        </Modal>
      )}
    </>
  );
}
