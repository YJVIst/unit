import { Database, Download, RefreshCw, Upload } from "lucide-react";
import React, { useContext, useEffect, useState } from "react";
import {
  bytes,
  Context,
  Field,
  Heading,
  Message,
  Modal,
  stamp,
  useData,
} from "../network";
import { PageSize, usePageSize } from "../pagination";
type Row = Record<string, any>;
const STORE = "astriva-maintenance-job";
function watch(job: Row) {
  sessionStorage.setItem(STORE, JSON.stringify(job));
  window.dispatchEvent(new Event("maintenance-job"));
}
export function MaintenanceMonitor() {
  const [job, J] = useState<Row | null>(() => {
      try {
        return JSON.parse(sessionStorage.getItem(STORE) || "null");
      } catch {
        return null;
      }
    }),
    [offline, O] = useState(false);
  useEffect(() => {
    const update = () => {
      try {
        J(JSON.parse(sessionStorage.getItem(STORE) || "null"));
      } catch {}
    };
    window.addEventListener("maintenance-job", update);
    return () => window.removeEventListener("maintenance-job", update);
  }, []);
  useEffect(() => {
    if (!job || job.state !== "running") return;
    let alive = true,
      running = false;
    const poll = async () => {
      if (running) return;
      running = true;
      try {
        const r = await fetch("/api/maintenance/progress/" + job.id, {
          headers: { "X-Maintenance-Key": job.monitor_key },
          cache: "no-store",
          signal: AbortSignal.timeout(10000),
        });
        if (!r.ok) throw Error();
        const v = await r.json();
        if (alive) {
          const next = { ...v, monitor_key: job.monitor_key };
          J(next);
          O(false);
          sessionStorage.setItem(STORE, JSON.stringify(next));
        }
      } catch {
        if (alive) O(true);
      } finally {
        running = false;
      }
    };
    void poll();
    const timer = setInterval(poll, 3000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [job?.id, job?.state]);
  if (!job) return null;
  return (
    <aside
      className={
        "maintenance-banner " + (job.state === "failed" ? "failed" : "")
      }
      role="status"
    >
      <div>
        <strong>
          {job.state === "running"
            ? "维护任务进行中"
            : job.state === "succeeded"
              ? "维护任务已完成"
              : "维护任务未完成"}
        </strong>
        <p>
          {offline
            ? "主控暂时无法连接，维护服务仍独立运行，正在等待恢复…"
            : job.error || job.phase}
        </p>
        {job.state === "succeeded" && job.kind === "restore" && (
          <p>请使用备份中的管理员账户重新登录。</p>
        )}
      </div>
      {job.state === "running" ? (
        <progress max={100} value={job.progress || 0} />
      ) : (
        <button
          className="secondary"
          onClick={() => {
            sessionStorage.removeItem(STORE);
            J(null);
            location.reload();
          }}
        >
          刷新页面
        </button>
      )}
    </aside>
  );
}
function JobTable({ items }: { items: Row[] }) {
  return (
    <div className="table-scroll">
      <table>
        <thead>
          <tr>
            <th>操作</th>
            <th>状态</th>
            <th>进度</th>
            <th>时间（HKT）</th>
          </tr>
        </thead>
        <tbody>
          {items.map((j) => (
            <tr key={j.id}>
              <td>
                {{
                  update: "面板更新",
                  backup: "导出备份",
                  restore: "数据恢复",
                }[j.kind as string] || j.version}
              </td>
              <td>
                <span
                  className={
                    "badge " +
                    (j.state === "failed"
                      ? "red"
                      : j.state === "succeeded"
                        ? "green"
                        : "blue")
                  }
                >
                  {
                    {
                      pending: "等待被控",
                      running: "处理中",
                      succeeded: "已完成",
                      failed: "未完成",
                    }[j.state as string]
                  }
                </span>
              </td>
              <td className="maintenance-message">
                {j.error || j.message || j.phase}
              </td>
              <td>{stamp(j.created_at)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {!items.length && <p className="muted">暂无维护记录</p>}
    </div>
  );
}
export function MaintenancePage({ recovery = false }: { recovery?: boolean }) {
  const api = useContext(Context),
    data = useData<Row>("/admin/maintenance", true),
    [release, R] = useState<Row | null>(null),
    [busy, B] = useState(false),
    [error, E] = useState(""),
    [ok, O] = useState(""),
    [mode, M] = useState(""),
    [password, P] = useState(""),
    [phrase, S] = useState(""),
    [again, A] = useState(""),
    [confirm, C] = useState(""),
    [file, F] = useState<File | null>(null),
    [upload, U] = useState(0),
    [remove, D] = useState("");
  const ready = data.data?.ready,
    active = data.data?.jobs?.some((j: Row) => j.state === "running");
  function open(kind: string) {
    M(kind);
    P("");
    S("");
    A("");
    C("");
    F(null);
    U(0);
    E("");
    O("");
  }
  async function check() {
    B(true);
    E("");
    try {
      R(await api<Row>("/admin/maintenance/check", "POST", {}));
    } catch (e) {
      E((e as Error).message);
    } finally {
      B(false);
    }
  }
  const newer =
    release && compare(release.version, data.data?.current || "0.0.0") > 0;
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    B(true);
    E("");
    let uploadId = "",
      started = false;
    try {
      if (mode === "backup" && phrase !== again)
        throw Error("两次备份密码不一致");
      if (mode === "restore") {
        if (confirm !== "恢复数据" || !file)
          throw Error("请选择备份并输入“恢复数据”确认");
        const u = await api<Row>("/admin/maintenance/uploads", "POST", {});
        uploadId = u.id;
        if (file.size > u.max_size || file.size === 0)
          throw Error("备份文件大小超出允许范围");
        for (let offset = 0; offset < file.size; offset += u.chunk_size) {
          let last: unknown;
          for (let retry = 0; retry < 3; retry++) {
            try {
              await api(
                `/admin/maintenance/uploads/${u.id}/${offset}`,
                "PUT",
                file.slice(offset, offset + u.chunk_size),
              );
              last = null;
              break;
            } catch (e) {
              last = e;
            }
          }
          if (last) throw last;
          U(
            Math.min(
              100,
              Math.round(((offset + u.chunk_size) / file.size) * 100),
            ),
          );
        }
      }
      const job = await api<Row>("/admin/maintenance/jobs", "POST", {
        kind: mode,
        password,
        backup_password: phrase,
        version: release?.version || "",
        upload_id: uploadId,
        confirmation:
          mode === "restore"
            ? "RESTORE"
            : mode === "backup"
              ? "BACKUP"
              : "UPDATE",
      });
      started = true;
      watch(job);
      M("");
      P("");
      S("");
      A("");
      F(null);
      data.refresh();
      O("维护任务已提交，可在上方查看进度。");
    } catch (e) {
      E((e as Error).message);
    } finally {
      if (uploadId && !started)
        try {
          await api("/admin/maintenance/uploads/" + uploadId, "DELETE");
        } catch {}
      B(false);
    }
  }
  return (
    <>
      <Heading
        title={recovery ? "数据备份与恢复" : "面板更新"}
        sub={
          recovery
            ? "导出加密备份，或将数据恢复到备份时的状态。"
            : "从 GitHub 官方仓库检查正式版本，确认后更新主控。"
        }
      />
      <Message text={error || (!active ? data.error : "")} />
      <Message text={ok} good />
      {!ready && (
        <section className="card">
          <h3>维护服务尚未就绪</h3>
          <p>{data.data?.message || "正在检查维护服务…"}</p>
          <p>
            自动安装会配置维护服务；手动部署可按部署教程绑定自己的程序路径、环境文件和
            systemd 服务。
          </p>
        </section>
      )}
      {!recovery ? (
        <section className="card maintenance-card">
          <div className="card-heading">
            <h3>
              <RefreshCw size={19} /> 当前主控
            </h3>
            <span className="badge blue">v{data.data?.current || "—"}</span>
          </div>
          <p className="muted">
            更新来源：YJVIst/Astriva · {data.data?.arch || "检测中"}
          </p>
          <div className="row-actions">
            <button
              className="secondary"
              disabled={!ready || busy || active}
              onClick={() => void check()}
            >
              <RefreshCw size={16} />
              检查更新
            </button>
            {newer && (
              <button
                className="primary"
                disabled={busy || active}
                onClick={() => open("update")}
              >
                更新到 {release.version}
              </button>
            )}
          </div>
          {release && (
            <>
              <hr />
              <h3>
                {newer ? "发现新版本 " : "当前没有更高版本 "}
                {release.version}
              </h3>
              <p>发布时间：{stamp(release.published_at)}</p>
              <a href={release.url} target="_blank" rel="noreferrer">
                查看 GitHub 发布说明
              </a>
              <details>
                <summary>版本说明</summary>
                <div className="document-body maintenance-notes">
                  {release.notes}
                </div>
              </details>
            </>
          )}
        </section>
      ) : (
        <>
          <div className="maintenance-grid">
            <section className="card">
              <h3>
                <Database size={19} /> 导出数据
              </h3>
              <p>
                包含用户、套餐、订单、工单、节点配置及解密密钥。使用独立备份密码加密，请将密码与文件分开保存。
              </p>
              <button
                className="primary"
                disabled={!ready || busy || active}
                onClick={() => open("backup")}
              >
                <Download size={16} />
                创建加密备份
              </button>
            </section>
            <section className="card">
              <h3>
                <Upload size={19} /> 恢复数据
              </h3>
              <p>
                恢复数据库与业务解密密钥，保留当前服务器的访问地址和数据库连接。恢复会覆盖备份之后产生的数据。
              </p>
              <button
                className="secondary"
                disabled={!ready || busy || active}
                onClick={() => open("restore")}
              >
                选择备份恢复
              </button>
            </section>
          </div>
          <section className="card">
            <h3>可下载的备份</h3>
            <div className="table-scroll">
              <table>
                <thead>
                  <tr>
                    <th>创建时间（HKT）</th>
                    <th>大小</th>
                    <th>操作</th>
                  </tr>
                </thead>
                <tbody>
                  {data.data?.backups?.map((b: Row) => (
                    <tr key={b.id}>
                      <td>{stamp(b.created_at)}</td>
                      <td>{bytes(b.size)}</td>
                      <td>
                        <div className="row-actions">
                          <a
                            className="secondary"
                            href={"/api/admin/maintenance/backups/" + b.id}
                            download
                          >
                            下载
                          </a>
                          <button
                            className="text-button danger"
                            disabled={active}
                            onClick={() => {
                              D(b.id);
                              P("");
                              E("");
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
            {!data.data?.backups?.length && (
              <p className="muted">尚未创建备份</p>
            )}
          </section>
        </>
      )}
      <section className="card">
        <h3>最近维护记录</h3>
        <JobTable items={data.data?.jobs || []} />
      </section>
      {mode && (
        <Modal
          title={
            {
              update: "确认更新面板",
              backup: "创建加密备份",
              restore: "确认恢复数据",
            }[mode] || "维护操作"
          }
          close={() => {
            if (!busy) M("");
          }}
        >
          <form className="stack-form" onSubmit={submit}>
            <Message text={error} />
            {mode === "update" && (
              <p>
                将更新到 {release?.version}
                。主控会短暂停止服务，维护服务会先保存数据库和程序回退快照；新版未通过健康检查时自动回退。较长停机可能使节点授权租约到期，建议在低峰期操作。
              </p>
            )}
            {mode === "restore" && (
              <>
                <p className="maintenance-warning">
                  恢复会覆盖备份之后新增或修改的数据，并使全部用户重新登录。请确认已导出当前数据；恢复后使用备份中的管理员账户登录。
                </p>
                <Field label="Astriva 加密备份文件">
                  <input
                    type="file"
                    accept=".yjb"
                    required
                    disabled={busy}
                    onChange={(e) => F(e.target.files?.[0] || null)}
                  />
                </Field>
                <p className="muted">
                  最大 {bytes(data.data?.max_upload || 2 * 1024 ** 3)}
                  ，支持分块上传；不接受 SQL 脚本。
                </p>
                <Field label="输入“恢复数据”确认">
                  <input
                    required
                    value={confirm}
                    disabled={busy}
                    onChange={(e) => C(e.target.value)}
                  />
                </Field>
              </>
            )}
            {mode !== "update" && (
              <>
                <Field label="备份密码">
                  <input
                    type="password"
                    required
                    minLength={12}
                    maxLength={128}
                    autoComplete="new-password"
                    value={phrase}
                    disabled={busy}
                    onChange={(e) => S(e.target.value)}
                  />
                </Field>
                {mode === "backup" && (
                  <>
                    <Field label="确认备份密码">
                      <input
                        type="password"
                        required
                        minLength={12}
                        maxLength={128}
                        autoComplete="new-password"
                        value={again}
                        disabled={busy}
                        onChange={(e) => A(e.target.value)}
                      />
                    </Field>
                    <p className="muted">
                      备份密码无法找回，遗失后将无法恢复该文件。
                    </p>
                  </>
                )}
              </>
            )}
            <Field label="当前管理员密码">
              <input
                type="password"
                autoComplete="current-password"
                required
                value={password}
                disabled={busy}
                onChange={(e) => P(e.target.value)}
              />
            </Field>
            {upload > 0 && (
              <div>
                <progress max={100} value={upload} />
                <p>上传进度 {upload}%</p>
              </div>
            )}
            <button
              className="primary"
              disabled={busy || (mode === "restore" && confirm !== "恢复数据")}
            >
              {busy
                ? "正在提交…"
                : mode === "restore"
                  ? "确认恢复"
                  : mode === "update"
                    ? "确认更新"
                    : "开始导出"}
            </button>
          </form>
        </Modal>
      )}
      {remove && (
        <Modal
          title="删除备份文件"
          close={() => {
            if (!busy) D("");
          }}
        >
          <p>此操作只删除服务器上的加密导出文件。请确认已下载所需备份。</p>
          <form
            className="stack-form"
            onSubmit={async (e) => {
              e.preventDefault();
              B(true);
              E("");
              try {
                await api("/admin/maintenance/backups/" + remove, "DELETE", {
                  password,
                });
                D("");
                P("");
                data.refresh();
              } catch (e) {
                E((e as Error).message);
              } finally {
                B(false);
              }
            }}
          >
            <Field label="当前管理员密码">
              <input
                type="password"
                required
                value={password}
                onChange={(e) => P(e.target.value)}
              />
            </Field>
            <Message text={error} />
            <button className="primary" disabled={busy}>
              确认删除
            </button>
          </form>
        </Modal>
      )}
    </>
  );
}
function compare(a: string, b: string) {
  const aa = a.replace(/^v/, "").split(".").map(Number),
    bb = b.replace(/^v/, "").split(".").map(Number);
  for (let i = 0; i < 3; i++) {
    if (aa[i] !== bb[i]) return aa[i] - bb[i];
  }
  return 0;
}
export function ServerUpdate({
  server,
  close,
}: {
  server: Row;
  close: () => void;
}) {
  const api = useContext(Context),
    [info, I] = useState<Row | null>(null),
    [error, E] = useState(""),
    [busy, B] = useState(false),
    [password, P] = useState(""),
    [sent, S] = useState(false),
    data = useData<Row>(`/admin/servers/${server.id}/update`, true);
  useEffect(() => {
    let alive = true;
    api<Row>(`/admin/servers/${server.id}/update-check`, "POST", {})
      .then((v) => {
        if (alive) I(v);
      })
      .catch((e) => {
        if (alive) E(e.message);
      });
    return () => {
      alive = false;
    };
  }, [api, server.id]);
  const active = data.data?.items?.some((j: Row) =>
    ["pending", "running"].includes(j.state),
  );
  return (
    <Modal
      title={"更新被控 · " + server.name}
      close={() => {
        if (!busy) close();
      }}
    >
      <Message text={error || data.error} />
      {!info && !error && <p>正在检查 GitHub 正式版本…</p>}
      {info && (
        <>
          <p>当前被控：{server.agent_version || "未安装"}</p>
          <p>
            最新组件：agent {info.release.components?.agent || "暂无组件清单"} ·{" "}
            {info.release.components?.core || "—"}
          </p>
          <p>当前内核：{server.core_version || "尚未上报"}</p>
          {!info.available ? (
            <p>{info.message || "当前没有可用的被控更新。"}</p>
          ) : (
            <form
              className="stack-form"
              onSubmit={async (e) => {
                e.preventDefault();
                B(true);
                E("");
                try {
                  await api(`/admin/servers/${server.id}/update`, "POST", {
                    version: info.release.version,
                    password,
                  });
                  P("");
                  S(true);
                  data.refresh();
                } catch (e) {
                  E((e as Error).message);
                } finally {
                  B(false);
                }
              }}
            >
              <p>
                更新会短暂重启此服务器上的代理服务，保留接入配置和流量上报日志；健康检查失败会回退。
              </p>
              <Field label="当前管理员密码">
                <input
                  type="password"
                  autoComplete="current-password"
                  required
                  value={password}
                  onChange={(e) => P(e.target.value)}
                />
              </Field>
              <button className="primary" disabled={busy || active || sent}>
                确认更新被控
              </button>
            </form>
          )}
        </>
      )}
      <JobTable items={data.data?.items || []} />
    </Modal>
  );
}

export function BulkServerUpdate({ close }: { close: () => void }) {
  const api = useContext(Context),
    [password, P] = useState(""),
    [busy, B] = useState(false),
    [error, E] = useState("");
  const [key, K] = useState(() => crypto.randomUUID()),
    [id, I] = useState(""),
    [page, S] = useState(1);
  const [size, Z] = usePageSize("server-update-batch");
  const data = useData<Row>(
    `/admin/server-updates/batch?page=${page}&page_size=${size}${id ? `&id=${id}` : ""}`,
    true,
  );
  const summary = data.data?.summary,
    batch = data.data?.batch;
  const states: Record<string, string> = {
    pending: "等待执行",
    running: "正在更新",
    succeeded: "更新成功",
    failed: "更新失败",
    skipped: "已跳过",
  };
  return (
    <Modal
      title="检查并更新全部服务器"
      close={() => {
        if (!busy) close();
      }}
    >
      <Message text={error || data.error} />
      <form
        className="stack-form"
        onSubmit={async (e) => {
          e.preventDefault();
          B(true);
          E("");
          try {
            const r = await api<Row>("/admin/server-updates/batch", "POST", {
              password,
              idempotency: key,
            });
            P("");
            I(r.id);
            S(1);
            K(crypto.randomUUID());
            data.refresh();
          } catch (e) {
            E((e as Error).message);
          } finally {
            B(false);
          }
        }}
      >
        <p>
          仅更新需要升级的 agent 或内核。每个批次最多同时更新 3
          台服务器，更新期间对应节点会短暂重启。
        </p>
        <Field label="当前管理员密码">
          <input
            type="password"
            autoComplete="current-password"
            required
            value={password}
            onChange={(e) => P(e.target.value)}
            disabled={busy}
          />
        </Field>
        <button className="primary" disabled={busy || !password}>
          {busy ? "正在验证并检查…" : "确认并检查全部服务器"}
        </button>
      </form>
      {batch && (
        <section>
          <hr />
          <h3>批次结果 · {stamp(batch.created_at)}</h3>
          <p className="muted">
            Agent {batch.components.agent} · 内核 {batch.components.core}
          </p>
          <p>
            共 {summary.total} 台 · 已跳过 {summary.skipped} · 等待{" "}
            {summary.pending} · 正在更新 {summary.running} · 成功{" "}
            {summary.succeeded} · 失败 {summary.failed}
          </p>
          <p className="muted">任务和结果会保留，关闭窗口不影响后台执行。</p>
          <div className="table-scroll">
            <table>
              <thead>
                <tr>
                  <th>服务器</th>
                  <th>状态</th>
                  <th>结果</th>
                </tr>
              </thead>
              <tbody>
                {data.data?.items.map((s: Row) => (
                  <tr key={s.server_id}>
                    <td>{s.name}</td>
                    <td>
                      <span
                        className={
                          "badge " +
                          (s.state === "failed"
                            ? "red"
                            : s.state === "succeeded"
                              ? "green"
                              : "neutral")
                        }
                      >
                        {states[s.state]}
                      </span>
                    </td>
                    <td>{s.message}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="row-actions">
            <PageSize
              size={size}
              change={(n) => {
                Z(n);
                S(1);
              }}
            />
            <button
              className="secondary"
              disabled={page <= 1}
              onClick={() => S(page - 1)}
            >
              上一页
            </button>
            <span>
              {page} / {Math.max(1, Math.ceil(summary.total / size))}
            </span>
            <button
              className="secondary"
              disabled={page * size >= summary.total}
              onClick={() => S(page + 1)}
            >
              下一页
            </button>
          </div>
        </section>
      )}
    </Modal>
  );
}
