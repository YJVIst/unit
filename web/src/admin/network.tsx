import { countryCodes } from "./country-codes";
import {
  Check,
  KeyRound,
  Layers,
  Network,
  Plus,
  RefreshCw,
  Server,
  ShieldCheck,
} from "lucide-react";
import { useContext, useEffect, useState } from "react";
import { usePageSize } from "../pagination";
import { RichText, RichTextPreview } from "../rich-text";
import { oneTimeOnly, planCycles, purchaseCycles } from "../plan-prices";
import { BulkServerUpdate, ServerUpdate } from "./maintenance";
import {
  NodeProtocolOptions,
  newProtocols,
  nodeDefaultMode,
  protocolLabel,
  type NodeOptions,
} from "./node-options";

import {
  Actions,
  Context,
  Field,
  Heading,
  ListPager,
  Message,
  Modal,
  Toggle,
  bytes,
  stamp,
  useData,
  useUserSearch,
} from "../network";
function Confirm({
  title,
  text,
  run,
  close,
  done,
}: {
  title: string;
  text: string;
  run: () => Promise<unknown>;
  close: () => void;
  done: () => void;
}) {
  const [error, setError] = useState(""),
    [busy, setBusy] = useState(false);
  return (
    <Modal title={title} close={close}>
      <p className="dialog-description network-description">{text}</p>
      <Message text={error} />
      <form
        onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          try {
            await run();
            done();
          } catch (e) {
            setError((e as Error).message);
          } finally {
            setBusy(false);
          }
        }}
      >
        <Actions busy={busy} close={close} label="确认操作" />
      </form>
    </Modal>
  );
}
type EngineStatus = {
  state: "running" | "idle" | "failed" | "waiting";
  message: string;
  restart: number;
};
const engineLabels = {
  running: "运行中",
  idle: "空闲",
  failed: "故障重试中",
  waiting: "等待就绪",
};
type ServerData = {
  engine_report?: {
    revision: string;
    states: Record<string, EngineStatus>;
  } | null;
  engine_restarts?: Record<string, number>;
  enable_bbr: boolean;
  network_tuning?: {
    status?: string;
    message?: string;
    warnings?: string[];
    parameters?: Record<string, string>;
  };
  traffic_upload: number;
  traffic_download: number;
  id: number;
  name: string;
  host: string;
  inventory?: {
    country_code?: string;
    public_ip?: string;
    provider?: string;
    asn?: number;
    public_detected?: boolean;
    checked_at?: number;
    interfaces?: { name: string; addresses: string[] }[];
  };
  enabled: boolean;
  last_seen: string | null;
  agent_version: string;
  core_version: string;
  xray_version?: string;
  desired_revision: string;
  applied_revision: string;
  running: boolean;
  last_error: string;
  deploy_state: string;
  deploy_error: string;
};
type Plan = {
  metered_rate: number;
  metered_min: number;
  renewals_paused: boolean;
  active_users?: number;
  listed: boolean;
  version: number;
  apply_existing?: boolean;
  id: number;
  device_limit: number;
  prices: Record<string, number | null>;
  name: string;
  description: string;
  price_cents: number;
  traffic_bytes: number;
  enabled: boolean;
};
type RateSchedule = {
  enabled: boolean;
  windows: { start: string; end: string; multiplier_bps: number }[];
};
type Node = {
  rate_schedule: RateSchedule;
  current_multiplier_bps: number;
  protocol_options: NodeOptions;
  protocol: string;
  ss_method: string;
  ss_obfs: string;
  ss_host: string;
  multiplier_bps: number;
  online_users: number;
  id: number;
  name: string;
  server_id: number;
  server_name: string;
  server_enabled: boolean;
  server_online: boolean;
  server_running: boolean;
  address: string;
  port: number;
  relay_port: number | null;
  sni: string;
  insecure: boolean;
  padding: string[];
  cert_mode: string;
  cert_domain: string;
  acme_email: string;
  certificate: string;
  enabled: boolean;
  plan_ids: number[];
};
type Grant = {
  metered_rate: number;
  metered_paused: boolean;
  metered_limit?: "daily" | "monthly" | "";
  plan_id: number;
  prices: Record<string, number>;
  next_reset_at: string;
  one_time?: boolean;
  id: number;
  user_id: number;
  user_name: string;
  email: string;
  plan_name: string;
  quota_bytes: number;
  upload: number;
  download: number;
  expires_at: string;
  enabled: boolean;
  plan_enabled: boolean;
  user_enabled: boolean;
};
function ServerForm({
  close,
  done,
}: {
  close: () => void;
  done: (command: string) => void;
}) {
  const api = useContext(Context),
    [name, setName] = useState(""),
    [bbr, setBbr] = useState(false),
    [error, E] = useState(""),
    [busy, B] = useState(false);
  return (
    <Modal title="添加服务器" close={close}>
      <form
        className="stack-form"
        onSubmit={async (e) => {
          e.preventDefault();
          B(true);
          E("");
          try {
            const r = await api<{ command: string }>("/admin/servers", "POST", {
              name,
              enable_bbr: bbr,
            });
            done(r.command);
          } catch (e) {
            E((e as Error).message);
          } finally {
            B(false);
          }
        }}
      >
        <Field label="服务器名称">
          <input
            required
            maxLength={64}
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
        </Field>
        <label className="server-option">
          <input
            type="checkbox"
            checked={bbr}
            onChange={(e) => setBbr(e.target.checked)}
          />
          <span>启用 BBR / FQ</span>
        </label>
        <Message text={error} />
        <button className="primary" disabled={busy}>
          {busy ? "正在生成…" : "生成接入命令"}
        </button>
      </form>
    </Modal>
  );
}
function ServerEdit({
  server,
  close,
  done,
}: {
  server: ServerData;
  close: () => void;
  done: () => void;
}) {
  const api = useContext(Context),
    [name, N] = useState(server.name),
    [error, E] = useState(""),
    [busy, B] = useState(false);
  return (
    <Modal title="编辑服务器" close={close}>
      <form
        className="stack-form"
        onSubmit={async (e) => {
          e.preventDefault();
          B(true);
          E("");
          try {
            await api(`/admin/servers/${server.id}`, "PUT", { name });
            done();
          } catch (e) {
            E((e as Error).message);
          } finally {
            B(false);
          }
        }}
      >
        <Field label="服务器名称">
          <input
            required
            maxLength={64}
            value={name}
            onChange={(e) => N(e.target.value)}
          />
        </Field>
        <Message text={error} />
        <button className="primary" disabled={busy}>
          保存
        </button>
      </form>
    </Modal>
  );
}
function ServerDelete({
  server,
  close,
  done,
}: {
  server: ServerData;
  close: () => void;
  done: (message: string) => void;
}) {
  const api = useContext(Context),
    [force, F] = useState(false),
    [error, E] = useState(""),
    [busy, B] = useState(false);
  return (
    <Modal title={`删除 ${server.name}`} close={close}>
      <form
        className="stack-form"
        onSubmit={async (e) => {
          e.preventDefault();
          B(true);
          E("");
          try {
            const r = await api<{ cleanup: string }>(
              `/admin/servers/${server.id}?force=${force}`,
              "DELETE",
            );
            done(
              r.cleanup === "pending"
                ? "服务器已撤销接入，正在等待在线被控卸载。"
                : "服务器已撤销接入。离线机器无法远程清理，其已有授权将在租约到期后失效。",
            );
          } catch (e) {
            E((e as Error).message);
          } finally {
            B(false);
          }
        }}
      >
        <p>
          删除后接入凭据失效。在线服务器将清理本项目的被控程序；离线服务器需自行清理。
        </p>
        <label className="server-option">
          <input
            type="checkbox"
            checked={force}
            onChange={(e) => F(e.target.checked)}
          />
          <span>强制删除，同时删除该服务器下的全部节点</span>
        </label>
        <Message text={error} />
        <button className="primary" disabled={busy}>
          确认删除
        </button>
      </form>
    </Modal>
  );
}
const flagCodes = new Set(countryCodes);
const countryNames = new Intl.DisplayNames(["zh-CN"], { type: "region" });
function ServerCountryIcon({ code }: { code?: string }) {
  if (!code || !flagCodes.has(code)) {
    return (
      <span
        className="metric-icon blue"
        role="img"
        aria-label="国家未知"
        title="国家未知"
      >
        <Server size={22} />
      </span>
    );
  }
  const name = countryNames.of(code) || code;
  return (
    <span className="metric-icon server-country" title={name}>
      <img src={`/flags/${code.toLowerCase()}.svg`} alt={name} width={28} height={21} />
    </span>
  );
}
export function ServersPage() {
  const [size, S] = usePageSize("servers");
  const api = useContext(Context),
    data = useData<{ items: ServerData[] }>("/admin/servers", true),
    [add, setAdd] = useState(false),
    [manual, setManual] = useState(""),
    [edit, setEdit] = useState<ServerData | null>(null),
    [remove, setRemove] = useState<ServerData | null>(null),
    [update, setUpdate] = useState<ServerData | null>(null),
    [bulkUpdate, setBulkUpdate] = useState(false),
    [confirm, setConfirm] = useState<{
      title: string;
      text: string;
      run: () => Promise<unknown>;
    } | null>(null),
    [message, setMessage] = useState<{ text: string } | null>(null);
  useEffect(() => {
    if (!message) return;
    const timer = setTimeout(() => setMessage(null), 3000);
    return () => clearTimeout(timer);
  }, [message]);
  const [page, P] = useState(1),
    [search, Q] = useState("");
  const filtered = (data.data?.items || []).filter((s) =>
    (s.name + " " + s.host + " " + (s.inventory?.public_ip || ""))
      .toLowerCase()
      .includes(search.toLowerCase()),
  );
  useEffect(() => {
    P((p) => Math.min(p, Math.max(1, Math.ceil(filtered.length / size))));
  }, [filtered.length, size]);
  return (
    <>
      {update && <ServerUpdate server={update} close={() => setUpdate(null)} />}
      {bulkUpdate && <BulkServerUpdate close={() => setBulkUpdate(false)} />}
      <Heading title="服务器管理">
        <button className="secondary" onClick={() => setBulkUpdate(true)}>
          <RefreshCw size={17} />
          一键更新全部服务器
        </button>
        <button className="primary" onClick={() => setAdd(true)}>
          <Plus size={17} />
          添加服务器
        </button>
      </Heading>
      <Message text={data.error} />
      <Message text={message?.text || ""} good />
      <div className="toolbar">
        <Field label="搜索服务器">
          <input
            value={search}
            onChange={(e) => {
              Q(e.target.value);
              P(1);
            }}
            placeholder="名称或 IP 地址"
          />
        </Field>
      </div>

      <div className="server-grid">
        {filtered.slice((page - 1) * size, page * size).map((s) => {
          const states = Object.entries(s.engine_report?.states ?? {});
          const partial =
            states.some(([, e]) => e.state === "running") &&
            states.some(
              ([, e]) => e.state === "failed" || e.state === "waiting",
            );
          const online =
            !!s.last_seen &&
            Date.now() - new Date(s.last_seen).getTime() < 30000;
          return (
            <section className="card server-card" key={s.id}>
              <div className="server-card-head">
                <ServerCountryIcon code={s.inventory?.country_code} />
                <div>
                  <h2>{s.name}</h2>
                  <p>{s.inventory?.public_ip || s.host || "等待接入"}</p>
                </div>
                <div className="server-status">
                  <span
                    className={
                      "badge " +
                      (!s.enabled ? "red" : online ? "green" : "neutral")
                    }
                  >
                    {!s.enabled ? "已停用" : online ? "已连接" : "未连接"}
                  </span>
                  {(s.enable_bbr ||
                    ["applied", "partial"].includes(
                      s.network_tuning?.status || "",
                    )) && (
                    <span
                      className={
                        "badge " +
                        (s.network_tuning?.status === "applied"
                          ? "green"
                          : s.network_tuning?.status === "partial"
                            ? "amber"
                            : ["failed", "unsupported"].includes(
                                  s.network_tuning?.status || "",
                                )
                              ? "red"
                              : "neutral")
                      }
                      title={
                        "BBR：" +
                        ((
                          {
                            applied: "已配置",
                            partial: "部分配置",
                            failed: "配置失败",
                            unsupported: "内核不支持",
                            restored: "已恢复",
                            unchanged: "未调整",
                          } as Record<string, string>
                        )[s.network_tuning?.status || ""] || "待部署")
                      }
                    >
                      BBR
                    </span>
                  )}
                </div>
              </div>
              <div className="server-details">
                <div>
                  <span>被控版本</span>
                  <b>{s.agent_version ? "v" + s.agent_version : "等待安装"}</b>
                </div>
                <div>
                  <span>转发内核</span>
                  <b>{s.core_version || "—"}</b>
                  {s.xray_version && <b>{s.xray_version}</b>}
                </div>
                <div>
                  <span>配置同步</span>
                  <b>
                    {s.desired_revision &&
                    s.desired_revision === s.applied_revision
                      ? "已同步"
                      : partial &&
                          online &&
                          s.engine_report?.revision === s.desired_revision
                        ? "部分同步"
                        : "等待同步"}
                  </b>
                </div>
                <div>
                  <span>内核运行</span>
                  <b>
                    {s.enabled && online
                      ? partial
                        ? "部分运行"
                        : states.length
                          ? states.some(([, e]) => e.state === "running")
                            ? "运行中"
                            : states.every(([, e]) => e.state === "idle")
                              ? "空闲"
                              : "未运行"
                          : s.running
                            ? "运行中"
                            : "未运行"
                      : "未运行"}
                  </b>
                </div>
                <div>
                  <span>累计代理流量</span>
                  <b>{bytes(s.traffic_upload + s.traffic_download)}</b>
                  <small>
                    上传 {bytes(s.traffic_upload)} / 下载{" "}
                    {bytes(s.traffic_download)}
                  </small>
                </div>
                <div>
                  <span>最近上报</span>
                  <b>{stamp(s.last_seen)}</b>
                </div>
              </div>
              {s.deploy_state === "installing" && (
                <div className="info-inline">正在安装，请等待被控连接…</div>
              )}
              {states.length > 0 && (
                <div className="engine-list">
                  {states.map(([name, status]) => {
                    const pending =
                      (s.engine_restarts?.[name] ?? 0) !== status.restart;
                    const live = online && s.enabled;
                    return (
                      <div key={name}>
                        <b>{name}</b>
                        <span
                          className={
                            "badge " +
                            (!live
                              ? "neutral"
                              : status.state === "running"
                                ? "green"
                                : status.state === "failed"
                                  ? "red"
                                  : status.state === "waiting"
                                    ? "amber"
                                    : "neutral")
                          }
                        >
                          {!live
                            ? "离线"
                            : pending
                              ? "重启中"
                              : engineLabels[status.state]}
                        </span>
                        <button
                          className="text-button"
                          disabled={!live || pending || status.state === "idle"}
                          aria-label={"重启 " + name}
                          onClick={() =>
                            setConfirm({
                              title: "重启 " + name,
                              text:
                                "将中断「" +
                                s.name +
                                "」上 " +
                                name +
                                " 的连接，其他内核继续运行。",
                              run: () =>
                                api(
                                  "/admin/servers/" + s.id + "/restart-engine",
                                  "POST",
                                  { engine: name, restart: status.restart },
                                ),
                            })
                          }
                        >
                          重启
                        </button>
                        {status.message && <small>{status.message}</small>}
                      </div>
                    );
                  })}
                </div>
              )}
              <Message
                text={
                  s.deploy_error ||
                  (states.some(
                    ([, e]) => e.message && s.last_error?.includes(e.message),
                  )
                    ? ""
                    : s.last_error)
                }
              />

              <div className="server-actions">
                <button
                  className="secondary"
                  disabled={
                    !s.agent_version ||
                    !s.enabled ||
                    s.deploy_state === "installing"
                  }
                  onClick={() => setUpdate(s)}
                >
                  检查更新
                </button>
                <button
                  className="primary"
                  disabled={s.deploy_state === "installing"}
                  onClick={() =>
                    setConfirm({
                      title: s.agent_version ? "故障切换" : "重新生成接入命令",
                      text: "旧接入凭据将立即撤销。请在备用服务器执行新命令；原有节点配置与套餐绑定会恢复到新服务器。自定义域名请自行调整 DNS。",
                      run: async () => {
                        const r = await api<{ command: string }>(
                          `/admin/servers/${s.id}/${s.agent_version ? "failover" : "install-command"}`,
                          "POST",
                          {},
                        );
                        setManual(r.command);
                      },
                    })
                  }
                >
                  {s.agent_version ? "故障切换" : "生成接入命令"}
                </button>
                <button
                  className="secondary"
                  onClick={() =>
                    setConfirm({
                      title: s.enabled ? "停用服务器" : "启用服务器",
                      text: s.enabled
                        ? "停止此服务器上的全部节点，用户订阅也将移除这些节点。"
                        : "启用后，被控将重新获取有效节点与用户配置。",
                      run: () =>
                        api(`/admin/servers/${s.id}`, "PUT", {
                          name: s.name,
                          enabled: !s.enabled,
                        }),
                    })
                  }
                >
                  {s.enabled ? "停用" : "启用"}
                </button>
                <button className="secondary" onClick={() => setEdit(s)}>
                  编辑信息
                </button>
                <button
                  className="text-button danger-text"
                  onClick={() => setRemove(s)}
                >
                  删除
                </button>
              </div>
            </section>
          );
        })}
      </div>
      {data.data && !data.data.items.length && (
        <section className="card empty">
          <Server size={34} />
          <h3>连接第一台服务器</h3>
          <p>添加服务器后，一键安装 Rust 被控与代理内核。</p>
        </section>
      )}
      <ListPager
        page={page}
        total={filtered.length}
        size={size}
        change={P}
        onSize={(n) => {
          S(n);
          P(1);
        }}
      />
      {add && (
        <ServerForm
          close={() => setAdd(false)}
          done={(command) => {
            setManual(command);
            setAdd(false);
            data.refresh();
            setMessage({ text: "服务器已创建，请执行接入命令" });
          }}
        />
      )}
      {edit && (
        <ServerEdit
          server={edit}
          close={() => setEdit(null)}
          done={() => {
            setEdit(null);
            data.refresh();
          }}
        />
      )}
      {remove && (
        <ServerDelete
          server={remove}
          close={() => setRemove(null)}
          done={(message) => {
            setRemove(null);
            setMessage({ text: message });
            data.refresh();
          }}
        />
      )}
      {manual && (
        <Modal title="手动接入命令" close={() => setManual("")}>
          <Field
            label="安装命令"
            hint="10 分钟有效，请在对应服务器以 root 执行。旧被控令牌已撤销。"
          >
            <textarea rows={5} readOnly value={manual} />
          </Field>
          <button className="primary" onClick={() => setManual("")}>
            完成
          </button>
        </Modal>
      )}
      {confirm && (
        <Confirm
          {...confirm}
          close={() => setConfirm(null)}
          done={() => {
            setConfirm(null);
            data.refresh();
          }}
        />
      )}
    </>
  );
}
const paddingDefault =
  "stop=8\n0=30-30\n1=100-400\n2=400-500,c,500-1000,c,500-1000,c,500-1000,c,500-1000\n3=9-9,500-1000\n4=500-1000\n5=500-1000\n6=500-1000\n7=500-1000";
function NodeForm({
  copy = false,
  node,
  close,
  done,
}: {
  node: Node | null;
  copy?: boolean;
  close: () => void;
  done: () => void;
}) {
  const api = useContext(Context),
    servers = useData<{ items: ServerData[] }>("/admin/servers"),
    plans = useData<{ items: Plan[] }>("/admin/plans"),
    [form, setForm] = useState(
      node
        ? {
            ...node,
            name: copy ? `${node.name.slice(0, 58)} 副本` : node.name,
            private_key: "",
            multiplier: String(node.multiplier_bps / 10000),
          }
        : {
            protocol: "",
            protocol_options: {} as NodeOptions,
            ss_method: "2022-blake3-aes-128-gcm",
            ss_obfs: "none",
            ss_host: "",
            name: "",
            server_id: 0,
            address: "",
            port: 443,
            relay_port: null as number | null,
            sni: "",
            insecure: false,
            padding: [] as string[],
            cert_mode: "self_signed",
            cert_domain: "",
            acme_email: "",
            certificate: "",
            private_key: "",
            enabled: true,
            multiplier: "",
            rate_schedule: { enabled: false, windows: [] } as RateSchedule,
            plan_ids: [] as number[],
          },
    ),
    [padding, setPadding] = useState(node?.padding.join("\n") || ""),
    [error, setError] = useState(""),
    [busy, setBusy] = useState(false);
  const update = (v: Partial<typeof form>) => setForm((f) => ({ ...f, ...v }));
  return (
    <Modal
      title={
        !form.protocol
          ? "选择节点协议"
          : `${copy ? "复制" : node ? "编辑" : "添加"} ${protocolLabel(form.protocol)} 节点`
      }
      close={close}
    >
      {!form.protocol ? (
        <div className="protocol-options">
          <button
            type="button"
            className="protocol-option"
            onClick={() =>
              update({
                protocol: "anytls",
                ss_method: "",
                protocol_options: {},
                cert_mode: "self_signed",
              })
            }
          >
            <ShieldCheck size={22} />
            <span>
              <b>AnyTLS</b>
            </span>
          </button>
          <button
            type="button"
            className="protocol-option"
            onClick={() =>
              update({
                protocol: "shadowsocks",
                protocol_options: {},
                port: 8388,
                ss_method: "2022-blake3-aes-128-gcm",
              })
            }
          >
            <Network size={22} />
            <span>
              <b>Shadowsocks</b>
            </span>
          </button>
          {newProtocols.map((p) => (
            <button
              key={p.id}
              type="button"
              className="protocol-option"
              onClick={() => {
                update({
                  protocol: p.id,
                  protocol_options: {},
                  insecure: false,
                  ss_method: "",
                  ss_obfs: "none",
                  ss_host: "",
                  padding: [],
                  cert_mode: nodeDefaultMode(p.id),
                  sni: "",
                  cert_domain: "",
                  certificate: "",
                  private_key: "",
                });
                setPadding("");
              }}
            >
              <Network size={22} />
              <span>
                <b>{p.label}</b>
              </span>
            </button>
          ))}
        </div>
      ) : (
        <>
          <form
            className="stack-form"
            onSubmit={async (e) => {
              e.preventDefault();
              setBusy(true);
              setError("");
              try {
                const {
                  name,
                  server_id,
                  address,
                  port,
                  sni,
                  insecure,
                  cert_mode,
                  cert_domain,
                  acme_email,
                  certificate,
                  private_key,
                  enabled,
                  plan_ids,
                } = form;
                await api(
                  "/admin/nodes" + (node && !copy ? "/" + node.id : ""),
                  node && !copy ? "PUT" : "POST",
                  {
                    ...(copy && node && node.protocol === form.protocol
                      ? { copy_from: node.id }
                      : {}),
                    rate_schedule: form.rate_schedule,
                    multiplier:
                      form.multiplier === "" ? null : Number(form.multiplier),
                    protocol: form.protocol,
                    protocol_options: form.protocol_options,
                    ss_method:
                      form.protocol === "shadowsocks" ? form.ss_method : "",
                    ss_obfs:
                      form.protocol === "shadowsocks" ? form.ss_obfs : "none",
                    ss_host:
                      form.protocol === "shadowsocks" && form.ss_obfs === "http"
                        ? form.ss_host
                        : "",
                    transport: "tcp",
                    name,
                    server_id,
                    address,
                    port,
                    relay_enabled: form.relay_port != null,
                    relay_port: form.relay_port,
                    sni: sni || cert_domain,
                    insecure,
                    padding: padding
                      .split("\n")
                      .map((s) => s.trim())
                      .filter(Boolean),
                    cert_mode,
                    cert_domain,
                    acme_email,
                    certificate,
                    private_key,
                    enabled,
                    plan_ids,
                  },
                );
                done();
              } catch (e) {
                setError((e as Error).message);
              } finally {
                setBusy(false);
              }
            }}
          >
            <Message text={error || servers.error || plans.error} />
            <div
              className="node-protocol-rate-row"
              style={{
                display: "grid",
                gridTemplateColumns: "repeat(2, minmax(0, 1fr))",
                gap: 16,
                alignItems: "start",
              }}
            >
              <Field
                label="节点流量倍率"
                hint="留空为 1 倍，0 为不计费；最多支持四位小数。"
              >
                <input
                  type="number"
                  min="0"
                  max="100"
                  step="0.0001"
                  placeholder="1"
                  value={form.multiplier}
                  onChange={(e) => update({ multiplier: e.target.value })}
                />
              </Field>
              <Field label="节点协议">
                <select
                  value={form.protocol}
                  onChange={(e) => {
                    const protocol = e.target.value;
                    update({
                      protocol,
                      protocol_options: {},
                      ss_method:
                        protocol === "shadowsocks"
                          ? "2022-blake3-aes-128-gcm"
                          : "",
                      ss_obfs: "none",
                      ss_host: "",
                      padding: [],
                      insecure: false,
                      cert_mode:
                        protocol === "anytls"
                          ? "self_signed"
                          : protocol === "shadowsocks"
                            ? "none"
                            : nodeDefaultMode(protocol),
                      sni: "",
                      cert_domain: "",
                      certificate: "",
                      private_key: "",
                    });
                    setPadding("");
                  }}
                >
                  <option value="anytls">AnyTLS</option>
                  <option value="shadowsocks">Shadowsocks</option>
                  {newProtocols.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.label}
                    </option>
                  ))}
                </select>
              </Field>
            </div>
            <Toggle
              label="按时段启用动态倍率"
              on={form.rate_schedule.enabled}
              set={(enabled) =>
                update({
                  rate_schedule: {
                    ...form.rate_schedule,
                    enabled,
                    windows:
                      enabled && !form.rate_schedule.windows.length
                        ? [
                            {
                              start: "00:00",
                              end: "06:00",
                              multiplier_bps: 5000,
                            },
                          ]
                        : form.rate_schedule.windows,
                  },
                })
              }
            />
            {form.rate_schedule.enabled && (
              <section className="stack-form" aria-label="动态倍率时段">
                <p className="muted">
                  香港时间（UTC+8），结束时间不包含在时段内。支持跨午夜，其他时间使用默认倍率；按约
                  3 秒采样周期计量。
                </p>
                {form.rate_schedule.windows.map((window, index) => (
                  <div key={index} className="stack-form">
                    <div className="form-columns">
                      <Field label={`时段 ${index + 1} 开始`}>
                        <input
                          type="time"
                          required
                          value={window.start}
                          onChange={(e) =>
                            update({
                              rate_schedule: {
                                ...form.rate_schedule,
                                windows: form.rate_schedule.windows.map(
                                  (w, i) =>
                                    i === index
                                      ? { ...w, start: e.target.value }
                                      : w,
                                ),
                              },
                            })
                          }
                        />
                      </Field>
                      <Field label={`时段 ${index + 1} 结束`}>
                        <input
                          type="time"
                          required
                          value={window.end}
                          onChange={(e) =>
                            update({
                              rate_schedule: {
                                ...form.rate_schedule,
                                windows: form.rate_schedule.windows.map(
                                  (w, i) =>
                                    i === index
                                      ? { ...w, end: e.target.value }
                                      : w,
                                ),
                              },
                            })
                          }
                        />
                      </Field>
                    </div>
                    <div className="form-columns">
                      <Field label={`时段 ${index + 1} 倍率`}>
                        <input
                          type="number"
                          required
                          min="0"
                          max="100"
                          step="0.0001"
                          value={
                            Number.isFinite(window.multiplier_bps)
                              ? window.multiplier_bps / 10000
                              : ""
                          }
                          onChange={(e) =>
                            update({
                              rate_schedule: {
                                ...form.rate_schedule,
                                windows: form.rate_schedule.windows.map(
                                  (w, i) =>
                                    i === index
                                      ? {
                                          ...w,
                                          multiplier_bps:
                                            e.target.value === ""
                                              ? NaN
                                              : Math.round(
                                                  Number(e.target.value) *
                                                    10000,
                                                ),
                                        }
                                      : w,
                                ),
                              },
                            })
                          }
                        />
                      </Field>
                      <button
                        type="button"
                        className="text-button danger-text"
                        onClick={() =>
                          update({
                            rate_schedule: {
                              ...form.rate_schedule,
                              windows: form.rate_schedule.windows.filter(
                                (_, i) => i !== index,
                              ),
                            },
                          })
                        }
                      >
                        删除时段 {index + 1}
                      </button>
                    </div>
                  </div>
                ))}
                <button
                  type="button"
                  className="secondary"
                  disabled={form.rate_schedule.windows.length >= 8}
                  onClick={() =>
                    update({
                      rate_schedule: {
                        ...form.rate_schedule,
                        windows: [
                          ...form.rate_schedule.windows,
                          {
                            start: "06:00",
                            end: "12:00",
                            multiplier_bps: 10000,
                          },
                        ],
                      },
                    })
                  }
                >
                  添加时段
                </button>
              </section>
            )}
            <div className="form-columns">
              <Field label="节点名称">
                <input
                  required
                  maxLength={64}
                  value={form.name}
                  onChange={(e) => update({ name: e.target.value })}
                />
              </Field>
              <Field label="所属服务器">
                <select
                  required
                  value={form.server_id || ""}
                  onChange={(e) => update({ server_id: +e.target.value })}
                >
                  <option value="">请选择服务器</option>
                  {servers.data?.items.map((s) => (
                    <option key={s.id} value={s.id}>
                      {s.name} · {s.host}
                    </option>
                  ))}
                </select>
              </Field>
            </div>
            <Toggle
              label="中转模式"
              hint="请在中转服务器上将入口流量转发到节点服务端口。"
              on={form.relay_port != null}
              set={(on) => update({ relay_port: on ? form.port : null })}
            />
            <div className="form-columns">
              <Field
                label="连接地址"
                hint="客户端连接的域名或 IP，不包含协议与端口。"
              >
                <input
                  required
                  value={form.address}
                  onChange={(e) => update({ address: e.target.value })}
                  placeholder="node.example.com"
                />
              </Field>
              <Field
                label={form.relay_port != null ? "中转连接端口" : "连接端口"}
                hint={
                  form.relay_port != null
                    ? "订阅和客户端使用的中转入口端口。"
                    : copy
                    ? "同一服务器须使用未占用端口，也可选择另一台服务器。"
                    : "同时作为服务器上的节点监听端口。"
                }
              >
                <input
                  type="number"
                  min={1}
                  max={65535}
                  required
                  value={(form.relay_port ?? form.port) || ""}
                  onChange={(e) => update(form.relay_port != null
                    ? { relay_port: +e.target.value }
                    : { port: +e.target.value })}
                />
              </Field>
              {form.relay_port != null && (
                <Field label="节点服务端口" hint="节点内核在所属服务器上实际监听的端口。">
                  <input type="number" min={1} max={65535} required
                    value={form.port || ""}
                    onChange={(e) => update({ port: +e.target.value })}
                  />
                </Field>
              )}
            </div>
            {newProtocols.some((p) => p.id === form.protocol) && (
              <>
                {!["socks", "snell", "shadowtls"].includes(form.protocol) && (
                  <Field label="连接加密">
                    <select
                      value={
                        form.cert_mode === "none"
                          ? "none"
                          : form.cert_mode === "reality"
                            ? "reality"
                            : "tls"
                      }
                      onChange={(e) =>
                        update({
                          cert_mode:
                            e.target.value === "tls"
                              ? "self_signed"
                              : e.target.value,
                        })
                      }
                    >
                      {!["hysteria", "hysteria2", "tuic", "naive"].includes(
                        form.protocol,
                      ) && <option value="none">不启用 TLS</option>}
                      <option value="tls">TLS 证书</option>
                      {["vless", "trojan"].includes(form.protocol) && (
                        <option value="reality">REALITY</option>
                      )}
                    </select>
                  </Field>
                )}
                {form.cert_mode === "reality" && (
                  <Field label="服务器名称指示（SNI）">
                    <input
                      required
                      value={form.sni}
                      onChange={(e) => update({ sni: e.target.value })}
                    />
                  </Field>
                )}
                <NodeProtocolOptions
                  protocol={form.protocol}
                  options={form.protocol_options}
                  mode={form.cert_mode}
                  update={(v) => update({ protocol_options: v })}
                />
              </>
            )}
            {form.protocol === "shadowsocks" ? (
              <>
                <div className="form-columns">
                  <Field label="加密类型">
                    <select
                      value={form.ss_method}
                      onChange={(e) => update({ ss_method: e.target.value })}
                    >
                      <option value="2022-blake3-aes-128-gcm">
                        2022 · AES-128-GCM
                      </option>
                      <option value="2022-blake3-aes-256-gcm">
                        2022 · AES-256-GCM
                      </option>
                      <option value="2022-blake3-chacha20-poly1305">
                        2022 · ChaCha20-Poly1305
                      </option>
                    </select>
                  </Field>
                  <Field label="传输类型">
                    <select value="tcp" disabled>
                      <option value="tcp">TCP</option>
                    </select>
                  </Field>
                </div>
                <Field label="伪装类型">
                  <select
                    value={form.ss_obfs}
                    onChange={(e) =>
                      update({ ss_obfs: e.target.value, ss_host: "" })
                    }
                  >
                    <option value="none">none</option>
                    <option value="http">http</option>
                  </select>
                </Field>
                {form.ss_obfs === "http" && (
                  <Field label="Host">
                    <input
                      required
                      value={form.ss_host}
                      onChange={(e) => update({ ss_host: e.target.value })}
                      placeholder="www.example.com"
                    />
                  </Field>
                )}
              </>
            ) : !["none", "reality"].includes(form.cert_mode) ? (
              <>
                <Field
                  label="服务器名称指示（SNI）"
                  hint="留空使用证书域名，用于客户端 TLS 握手与证书校验。"
                >
                  <input
                    value={form.sni}
                    onChange={(e) => update({ sni: e.target.value })}
                    placeholder="与证书覆盖的域名一致"
                  />
                </Field>
                {form.protocol !== "naive" && (
                  <Toggle
                    label="允许不安全连接"
                    hint="开启后客户端不验证服务器证书，TLS 加密仍然启用。"
                    on={form.insecure}
                    set={(v) => update({ insecure: v })}
                  />
                )}
                <div className="form-section-label">
                  <ShieldCheck size={17} />
                  TLS 证书
                </div>
                <div className="form-columns">
                  <Field label="证书方案">
                    <select
                      value={form.cert_mode}
                      onChange={(e) =>
                        update({
                          cert_mode: e.target.value,
                          certificate: "",
                          private_key: "",
                        })
                      }
                    >
                      <option value="self_signed">自签证书</option>
                      <option value="acme">ACME 自动申请与续期</option>
                      <option value="uploaded">上传 CERT / PEM 证书</option>
                    </select>
                  </Field>
                  <Field label="证书域名">
                    <input
                      required
                      value={form.cert_domain}
                      onChange={(e) => update({ cert_domain: e.target.value })}
                      placeholder="node.example.com"
                    />
                  </Field>
                </div>
                {form.cert_mode === "self_signed" && (
                  <div className="info-inline">
                    自动生成专用自签证书。关闭不安全连接时，sing-box
                    订阅附带证书，Clash 订阅使用证书指纹固定身份。
                  </div>
                )}
                {form.cert_mode === "acme" && (
                  <>
                    <Field label="ACME 邮箱（可选）">
                      <input
                        type="email"
                        value={form.acme_email}
                        onChange={(e) => update({ acme_email: e.target.value })}
                      />
                    </Field>
                    <div className="info-inline">
                      证书域名必须直接解析到所属服务器，公网 TCP 80
                      需可访问且未被其他服务占用。被控通过 HTTP-01
                      自动申请和续期，不修改其他服务。
                    </div>
                  </>
                )}
                {form.cert_mode === "uploaded" && (
                  <>
                    <Field label="证书链（PEM / CERT）">
                      <input
                        type="file"
                        accept=".pem,.crt,.cer,.cert"
                        onChange={async (e) => {
                          const file = e.target.files?.[0];
                          if (file) update({ certificate: await file.text() });
                        }}
                      />
                      <textarea
                        required
                        rows={5}
                        spellCheck={false}
                        value={form.certificate}
                        onChange={(e) =>
                          update({ certificate: e.target.value })
                        }
                      />
                    </Field>
                    <Field
                      label="证书私钥"
                      hint={
                        node
                          ? "私钥不会回显；留空保留原有上传私钥。"
                          : "支持未加密 PEM 私钥。"
                      }
                    >
                      <input
                        type="file"
                        accept=".pem,.key"
                        onChange={async (e) => {
                          const file = e.target.files?.[0];
                          if (file) update({ private_key: await file.text() });
                        }}
                      />
                      <textarea
                        required={!node}
                        rows={4}
                        spellCheck={false}
                        value={form.private_key}
                        onChange={(e) =>
                          update({ private_key: e.target.value })
                        }
                      />
                    </Field>
                  </>
                )}
              </>
            ) : null}
            <div className="form-section-label">
              <Layers size={17} />
              绑定套餐 <span>必选 · 可多选</span>
            </div>
            <div className="plan-checkboxes" role="group" aria-label="绑定套餐">
              {plans.data?.items.map((p) => (
                <label
                  key={p.id}
                  className={
                    form.plan_ids.includes(p.id)
                      ? "plan-option selected"
                      : "plan-option"
                  }
                >
                  <input
                    type="checkbox"
                    checked={form.plan_ids.includes(p.id)}
                    onChange={(e) =>
                      update({
                        plan_ids: e.target.checked
                          ? [...form.plan_ids, p.id]
                          : form.plan_ids.filter((id) => id !== p.id),
                      })
                    }
                  />
                  <span>
                    <b>{p.name}</b>
                    <small>
                      {p.metered_rate ? "按流量计费" : bytes(p.traffic_bytes)}
                      {!p.enabled ? " · 已停用" : ""}
                    </small>
                  </span>
                </label>
              ))}
              {plans.data && !plans.data.items.length && (
                <p>请先创建套餐，再添加节点。</p>
              )}
            </div>
            {form.protocol === "anytls" && (
              <>
                <hr className="node-section-divider" />
                <details className="padding-editor">
                  <summary>AnyTLS Padding Scheme 填充方案</summary>
                  <Field
                    label="Padding Scheme"
                    hint="留空使用内核默认方案。首行为 stop=N，后续每行填写包序号与长度范围。"
                  >
                    <textarea
                      rows={8}
                      spellCheck={false}
                      value={padding}
                      onChange={(e) => setPadding(e.target.value)}
                    />
                  </Field>
                  <button
                    type="button"
                    className="text-button"
                    onClick={() => setPadding(paddingDefault)}
                  >
                    填入默认方案
                  </button>
                </details>
              </>
            )}
            <Toggle
              label="启用节点"
              on={form.enabled}
              set={(v) => update({ enabled: v })}
            />
            <Actions busy={busy} close={close} />
          </form>
        </>
      )}
    </Modal>
  );
}
export function NodesPage() {
  const [size, S] = usePageSize("nodes");
  const api = useContext(Context),
    data = useData<{ items: Node[] }>("/admin/nodes", true),
    plans = useData<{ items: Plan[] }>("/admin/plans"),
    [edit, setEdit] = useState<Node | null | undefined>(undefined),
    [copy, setCopy] = useState<Node | null>(null),
    [remove, setRemove] = useState<Node | null>(null),
    [query, setQuery] = useState(""),
    [planFilter, setPlanFilter] = useState(""),
    [drag, setDrag] = useState<number | null>(null),
    [sortError, setSortError] = useState("");
  const [page, P] = useState(1);
  const filtered = (data.data?.items || []).filter(
    (n) =>
      (n.name + " " + n.server_name)
        .toLowerCase()
        .includes(query.toLowerCase()) &&
      (!planFilter || n.plan_ids.includes(Number(planFilter))),
  );
  async function move(from: number, to: number) {
    if (from === to || !data.data) return;
    const ids = data.data.items.map((n) => n.id);
    const target = ids.indexOf(to);
    ids.splice(ids.indexOf(from), 1);
    ids.splice(target, 0, from);
    try {
      await api("/admin/nodes/order", "POST", { ids });
      data.refresh();
      setSortError("");
    } catch (e) {
      setSortError((e as Error).message);
    }
  }
  useEffect(() => {
    P((p) => Math.min(p, Math.max(1, Math.ceil(filtered.length / size))));
  }, [filtered.length, size]);
  return (
    <>
      <Heading title="节点管理">
        <button className="primary" onClick={() => setEdit(null)}>
          <Plus size={17} />
          添加节点
        </button>
      </Heading>
      <Message text={data.error || sortError} />
      <section className="card">
        <div className="business-toolbar">
          <Field label="筛选节点名称">
            <input
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                P(1);
              }}
              placeholder="节点名称 / 服务器名称"
            />
          </Field>
          <Field label="筛选绑定套餐">
            <select
              value={planFilter}
              onChange={(e) => {
                setPlanFilter(e.target.value);
                P(1);
              }}
            >
              <option value="">全部套餐</option>
              {plans.data?.items.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </Field>
          <small>拖动节点行排序，订阅沿用此顺序。</small>
        </div>

        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>节点 / 服务器</th>
                <th>在线人数 / 倍率</th>
                <th>连接地址</th>
                <th>协议配置</th>
                <th>绑定套餐</th>
                <th>状态</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {filtered.slice((page - 1) * size, page * size).map((n) => (
                <tr
                  key={n.id}
                  draggable
                  onDragStart={() => setDrag(n.id)}
                  onDragOver={(e) => e.preventDefault()}
                  onDrop={(e) => {
                    e.preventDefault();
                    if (drag !== null) void move(drag, n.id);
                    setDrag(null);
                  }}
                >
                  <td>
                    <div className="cell-lines">
                      <b>
                        <span aria-hidden="true" className="drag-handle">
                          ⠿
                        </span>
                        {n.name}
                      </b>
                      <small>
                        {n.server_name} · {protocolLabel(n.protocol)}
                        <span
                          className={
                            "badge " +
                            (!n.server_enabled
                              ? "red"
                              : n.server_online
                                ? "green"
                                : "neutral")
                          }
                        >
                          {!n.server_enabled
                            ? "服务器停用"
                            : n.server_online
                              ? "服务器在线"
                              : "服务器离线"}
                        </span>
                      </small>
                    </div>
                  </td>
                  <td>
                    <b>{n.online_users || 0} 人</b>
                    <small>
                      {n.current_multiplier_bps / 10000} 倍
                      {n.rate_schedule.enabled ? " · 动态" : ""}
                    </small>
                  </td>
                  <td className="mono">
                    {n.address}:{n.relay_port ?? n.port}
                    {n.relay_port != null && <small>节点监听 {n.port}</small>}
                  </td>
                  <td>
                    {n.protocol === "shadowsocks" ? (
                      <div className="cell-lines">
                        <b>{n.ss_method}</b>
                        <small>
                          TCP · {n.ss_obfs}
                          {n.ss_obfs === "http" ? ` · ${n.ss_host}` : ""}
                        </small>
                      </div>
                    ) : (
                      <div className="cell-lines">
                        <b>
                          {
                            {
                              self_signed: "自签证书",
                              acme: "ACME",
                              uploaded: "上传证书",
                              none: "无本地 TLS",
                              reality: "REALITY",
                            }[n.cert_mode]
                          }
                        </b>
                        <small>
                          {n.sni}
                          {n.insecure ? " · 不验证证书" : ""}
                        </small>
                      </div>
                    )}
                  </td>
                  <td>
                    <div className="tag-list">
                      {n.plan_ids.map((id) => (
                        <span className="badge blue" key={id}>
                          {plans.data?.items.find((p) => p.id === id)?.name ||
                            "#" + id}
                        </span>
                      ))}
                    </div>
                  </td>
                  <td>
                    <span className={"badge " + (n.enabled ? "green" : "red")}>
                      {n.enabled ? "已启用" : "已停用"}
                    </span>
                  </td>
                  <td>
                    <div className="row-actions">
                      <button
                        className="text-button"
                        onClick={() => setEdit(n)}
                      >
                        编辑
                      </button>
                      <button
                        className="text-button"
                        onClick={() => setCopy(n)}
                      >
                        复制
                      </button>
                      <button
                        className="text-button danger-text"
                        onClick={() => setRemove(n)}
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
        {data.data && !data.data.items.length && (
          <div className="empty">
            <Network size={34} />
            <h3>创建你的第一个节点</h3>
            <p>先添加服务器与套餐，再选择节点协议。</p>
          </div>
        )}
      </section>
      <ListPager
        page={page}
        total={filtered.length}
        size={size}
        change={P}
        onSize={(n) => {
          S(n);
          P(1);
        }}
      />
      {edit !== undefined && (
        <NodeForm
          node={edit}
          close={() => setEdit(undefined)}
          done={() => {
            setEdit(undefined);
            data.refresh();
          }}
        />
      )}
      {copy && (
        <NodeForm
          node={copy}
          copy
          close={() => setCopy(null)}
          done={() => {
            setCopy(null);
            data.refresh();
          }}
        />
      )}
      {remove && (
        <Confirm
          title="删除节点"
          text="被控收到配置后会移除该节点，用户订阅也会同步移除。"
          run={() => api(`/admin/nodes/${remove.id}`, "DELETE")}
          close={() => setRemove(null)}
          done={() => {
            setRemove(null);
            data.refresh();
          }}
        />
      )}
    </>
  );
}
function PlanForm({
  plan,
  close,
  done,
}: {
  plan: Plan | null;
  close: () => void;
  done: () => void;
}) {
  const api = useContext(Context),
    [form, setForm] = useState(
      plan || {
        name: "",
        description: "",
        price_cents: 0,
        traffic_bytes: 107374182400,
        enabled: true,
        device_limit: 0,
        prices: {} as Record<string, number | null>,
        listed: true,
        renewals_paused: false,
        version: 0,
        apply_existing: false,
      },
    ),
    [metered, setMetered] = useState(!!plan?.metered_rate),
    [rate, setRate] = useState(
      plan?.metered_rate ? String(plan.metered_rate / 100) : "",
    ),
    [minimum, setMinimum] = useState(
      plan?.metered_min ? String(plan.metered_min / 100) : "",
    ),
    [gb, setGb] = useState((form.traffic_bytes / 1073741824).toString()),
    [prices, setPrices] = useState<Record<string, string>>(
      Object.fromEntries(
        Object.entries(form.prices || {}).map(([k, v]) => [
          k,
          v === null ? "" : String(v / 100),
        ]),
      ),
    ),
    [busy, setBusy] = useState(false),
    [error, setError] = useState("");
  return (
    <Modal title={plan ? "编辑套餐" : "创建套餐"} close={close}>
      <form
        className="stack-form"
        onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          setError("");
          try {
            const { name, description, enabled } = form;
            await api(
              "/admin/plans" + (plan ? "/" + plan.id : ""),
              plan ? "PUT" : "POST",
              {
                name,
                description,
                enabled,
                metered_rate: metered ? Math.round(+rate * 100) : 0,
                metered_min: metered ? Math.round(+minimum * 100) : 0,
                traffic_bytes: metered ? 1 : Math.round(+gb * 1073741824),
                price_cents: 0,
                listed: form.listed,
                renewals_paused: !metered && form.renewals_paused,
                version: form.version,
                apply_existing: !metered && !!form.apply_existing,
                device_limit: form.device_limit,
                prices: metered
                  ? {}
                  : Object.fromEntries(
                      Object.entries(prices)
                        .filter(([, v]) => v !== "")
                        .map(([k, v]) => [k, Math.round(Number(v) * 100)]),
                    ),
              },
            );
            done();
          } catch (e) {
            setError((e as Error).message);
          } finally {
            setBusy(false);
          }
        }}
      >
        <Message text={error} />
        <Field label="套餐名称">
          <input
            required
            maxLength={64}
            value={form.name}
            onChange={(e) => setForm({ ...form, name: e.target.value })}
          />
        </Field>
        <Field label="套餐说明" hint="支持 Markdown 和 HTML 排版。">
          <textarea
            rows={3}
            maxLength={1000}
            value={form.description}
            onChange={(e) => setForm({ ...form, description: e.target.value })}
          />
        </Field>
        <RichTextPreview label="预览套餐说明" source={form.description} />
        <Field
          label="计费方式"
          hint={plan ? "如需更换计费方式，请创建新套餐。" : undefined}
        >
          <select
            disabled={!!plan}
            value={metered ? "usage" : "fixed"}
            onChange={(e) => setMetered(e.target.value === "usage")}
          >
            <option value="fixed">固定流量（周期或一次性）</option>
            <option value="usage">按流量计费</option>
          </select>
        </Field>
        {metered && (
          <>
            <div className="form-columns">
              <Field label="每 GB 单价（元）">
                <input
                  type="number"
                  required
                  min="0.01"
                  max="1000000"
                  step="0.01"
                  value={rate}
                  onChange={(e) => setRate(e.target.value)}
                />
              </Field>
              <Field label="最低开通及恢复余额（元）">
                <input
                  type="number"
                  required
                  min="0.01"
                  max="1000000000"
                  step="0.01"
                  value={minimum}
                  onChange={(e) => setMinimum(e.target.value)}
                />
              </Field>
            </div>
            <p className="muted">
              双向流量按节点倍率结算，1 GB = 1024
              MB。已开通的用户沿用开通时的单价和余额门槛。
            </p>
          </>
        )}
        <div className="form-columns">
          {!metered && (
            <Field label="套餐流量（GB）">
              <input
                type="number"
                min="0.001"
                max="1048576"
                step="0.001"
                required
                value={gb}
                onChange={(e) => setGb(e.target.value)}
              />
            </Field>
          )}
          <Field
            label="连接设备限制"
            hint="0 为不限；按跨节点去重的在线出口 IP 计算。"
          >
            <input
              type="number"
              min="0"
              max="10000"
              required
              value={form.device_limit}
              onChange={(e) =>
                setForm({ ...form, device_limit: +e.target.value })
              }
            />
          </Field>
        </div>
        {!metered && (
          <>
            <h3>周期价格</h3>
            <p className="muted">
              单位：元。留空表示不支持此周期；填写 0
              表示免费。一次性流量不按月重置，无到期时间。
            </p>
            <div className="form-columns">
              {Object.entries(planCycles).map(([key, label]) => (
                <Field key={key} label={label + "价格（元）"}>
                  <input
                    type="number"
                    min="0"
                    max="1000000"
                    step="0.01"
                    placeholder="不支持"
                    value={prices[key] ?? ""}
                    onChange={(e) =>
                      setPrices({ ...prices, [key]: e.target.value })
                    }
                  />
                </Field>
              ))}
            </div>
          </>
        )}
        <Toggle
          label="上架套餐（允许新购）"
          on={form.listed}
          set={(listed) => setForm({ ...form, listed })}
          hint={
            metered
              ? "下架后停止新开通，已开通的用户仍可按原费率使用。"
              : "下架后停止新购，已有用户的续费由下方开关控制。"
          }
        />
        {!metered && (
          <Toggle
            label="暂停用户续费"
            on={form.renewals_paused}
            set={(renewals_paused) => setForm({ ...form, renewals_paused })}
            hint="对上架和下架套餐均生效。开启会取消待支付的续费订单，并暂停手动和自动续费。"
          />
        )}
        {plan && !metered && (
          <Toggle
            label="强制更新已有用户套餐"
            on={!!form.apply_existing}
            set={(apply_existing) => setForm({ ...form, apply_existing })}
            hint="同步流量上限，并清除用户单独设置的设备数使其跟随套餐；保留到期时间和已用流量。降低限额可能导致立即停用，请确认后保存。"
          />
        )}
        <Toggle
          label="启用套餐服务"
          on={form.enabled}
          set={(enabled) => setForm({ ...form, enabled })}
          hint="关闭后，已有用户也暂停使用此套餐的节点。"
        />
        <Actions busy={busy} close={close} />
      </form>
    </Modal>
  );
}
function PlanPrices({ prices }: Pick<Plan, "prices">) {
  const [first, ...others] = purchaseCycles(prices);
  return (
    <>
      {first ? (
        <div className="plan-price">
          <span>¥</span>
          {(prices[first]! / 100).toFixed(2)}
          <small>/ {planCycles[first]}</small>
        </div>
      ) : (
        <p>暂无新购价格</p>
      )}
      {others.length > 0 && (
        <small>
          {others
            .map((k) => planCycles[k] + " ¥" + (prices[k]! / 100).toFixed(2))
            .join(" · ")}
        </small>
      )}
    </>
  );
}
export function PlansPage() {
  const api = useContext(Context);
  const [remove, setRemove] = useState<Plan | null>(null);
  const data = useData<{ items: Plan[] }>("/admin/plans"),
    [edit, setEdit] = useState<Plan | null | undefined>(undefined);
  return (
    <>
      <Heading title="套餐管理">
        <button className="primary" onClick={() => setEdit(null)}>
          <Plus size={17} />
          创建套餐
        </button>
      </Heading>
      <Message text={data.error} />
      <div className="plan-grid">
        {data.data?.items.map((p) => (
          <section className="card plan-card" key={p.id}>
            <div className="plan-card-title">
              <span className="metric-icon purple">
                <Layers size={22} />
              </span>
              <span className={"badge " + (p.enabled ? "green" : "red")}>
                {p.enabled ? "服务已启用" : "已停用"} ·{" "}
                {p.listed ? "已上架" : "已下架"}
              </span>
            </div>
            <h2>{p.name}</h2>
            {p.description && (
              <RichText className="plan-description" source={p.description} />
            )}
            {p.metered_rate ? (
              <p>
                ¥{(p.metered_rate / 100).toFixed(2)} / GB · 最低余额 ¥
                {(p.metered_min / 100).toFixed(2)}
              </p>
            ) : (
              <PlanPrices prices={p.prices} />
            )}
            {p.renewals_paused && <small>已暂停用户续费</small>}
            <p>有效套餐人数：{p.active_users ?? 0} 人</p>
            <div className="plan-perks">
              <span>
                <Check size={16} />
                {p.metered_rate
                  ? "双向流量按量结算"
                  : bytes(p.traffic_bytes) + " 双向流量"}
              </span>
            </div>
            <button className="secondary wide" onClick={() => setEdit(p)}>
              编辑套餐
            </button>
            <button
              className="text-button danger-text"
              onClick={() => setRemove(p)}
            >
              删除套餐
            </button>
          </section>
        ))}
      </div>
      {data.data && !data.data.items.length && (
        <section className="card empty">
          <Layers size={34} />
          <h3>创建第一个套餐</h3>
        </section>
      )}
      {remove && (
        <Confirm
          title="删除套餐"
          text={`确定删除“${remove.name}”？仅可删除没有用户、绑定节点及待支付订单的套餐。历史订单和流量记录会保留。`}
          close={() => setRemove(null)}
          run={() => api(`/admin/plans/${remove.id}`, "DELETE")}
          done={() => {
            setRemove(null);
            data.refresh();
          }}
        />
      )}
      {edit !== undefined && (
        <PlanForm
          plan={edit}
          close={() => setEdit(undefined)}
          done={() => {
            setEdit(undefined);
            data.refresh();
          }}
        />
      )}
    </>
  );
}
function GrantForm({ close, done }: { close: () => void; done: () => void }) {
  const api = useContext(Context),
    [q, setQ] = useState(""),
    users = useUserSearch<{ items: { id: number; name: string; email: string }[] }>(
      "admin",
      q,
    ),
    plans = useData<{ items: Plan[] }>("/admin/plans"),
    [user, setUser] = useState(0),
    [plan, setPlan] = useState(0),
    [once, setOnce] = useState(false),
    [error, setError] = useState(""),
    [busy, setBusy] = useState(false);
  const prices = plans.data?.items.find((p) => p.id === plan)?.prices;
  const mixed = prices?.one_time != null && !oneTimeOnly(prices);
  return (
    <Modal title="为用户开通套餐" close={close}>
      <form
        className="stack-form"
        onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          setError("");
          try {
            await api("/admin/grants", "POST", {
              user_id: user,
              plan_id: plan,
              one_time: mixed ? once : undefined,
            });
            done();
          } catch (e) {
            setError((e as Error).message);
          } finally {
            setBusy(false);
          }
        }}
      >
        <Message text={error || users.error || plans.error} />
        <Field label="搜索用户">
          <input
            value={q}
            onChange={(e) => {
              setQ(e.target.value);
              setUser(0);
            }}
            maxLength={2048}
            autoComplete="off"
            spellCheck={false}
            placeholder="昵称、邮箱或订阅链接"
          />
        </Field>
        <Field label="选择用户">
          <select
            required
            value={user || ""}
            onChange={(e) => setUser(+e.target.value)}
          >
            <option value="">请选择用户</option>
            {users.data?.items.map((u) => (
              <option key={u.id} value={u.id}>
                {u.name} · {u.email}
              </option>
            ))}
          </select>
        </Field>
        <Field label="选择套餐">
          <select
            required
            value={plan || ""}
            onChange={(e) => {
              setPlan(+e.target.value);
              setOnce(false);
            }}
          >
            <option value="">请选择套餐</option>
            {plans.data?.items
              .filter((p) => p.enabled)
              .map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name} ·{" "}
                  {p.metered_rate ? "按流量计费" : bytes(p.traffic_bytes)}
                </option>
              ))}
          </select>
        </Field>
        {mixed && <Toggle label="按一次性流量开通" on={once} set={setOnce} />}
        <div className="info-inline">
          {prices &&
            (oneTimeOnly(prices) || (mixed && once)) &&
            "一次性流量无到期时间。"}
          已有套餐会被替换，流量额度重新计算。
        </div>
        <Actions busy={busy} close={close} label="确认开通" />
      </form>
    </Modal>
  );
}
const grantState = (g: Grant) =>
  !g.enabled
    ? "已撤销"
    : !g.plan_enabled || g.user_enabled === false
      ? "已暂停"
      : !g.one_time && new Date(g.expires_at).getTime() <= Date.now()
        ? "已过期"
        : g.metered_rate
          ? g.metered_paused
            ? g.metered_limit === "monthly"
              ? "达到月上限，已暂停"
              : g.metered_limit === "daily"
                ? "达到日上限，已暂停"
                : "余额不足，已暂停"
            : "使用中"
          : g.upload + g.download >= g.quota_bytes
            ? "流量用尽"
            : "使用中";
export function GrantsPage() {
  const api = useContext(Context),
    data = useData<{ items: Grant[] }>("/admin/grants", true),
    [add, setAdd] = useState(false),
    [revoke, setRevoke] = useState<Grant | null>(null);
  return (
    <>
      <Heading
        title="订阅授权"
        sub="最近 500 条套餐授权，管理有效期与多服务器共享流量。"
      >
        <button className="primary" onClick={() => setAdd(true)}>
          <Plus size={17} />
          开通套餐
        </button>
      </Heading>
      <Message text={data.error} />
      <section className="card">
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>用户</th>
                <th>套餐</th>
                <th>已用 / 总流量</th>
                <th>到期时间</th>
                <th>状态</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {data.data?.items.map((g) => (
                <tr key={g.id}>
                  <td>
                    <div className="cell-lines">
                      <b>{g.user_name}</b>
                      <small>{g.email}</small>
                    </div>
                  </td>
                  <td>{g.plan_name}</td>
                  <td>
                    <div className="cell-lines">
                      <b>
                        {bytes(g.upload + g.download)} /{" "}
                        {g.metered_rate ? "按量计费" : bytes(g.quota_bytes)}
                      </b>
                      <small>
                        ↑ {bytes(g.upload)}　↓ {bytes(g.download)}
                      </small>
                    </div>
                  </td>
                  <td>{g.one_time ? "无到期时间" : stamp(g.expires_at)}</td>
                  <td>
                    <span
                      className={
                        "badge " +
                        (grantState(g) === "使用中" ? "green" : "neutral")
                      }
                    >
                      {grantState(g)}
                    </span>
                  </td>
                  <td>
                    {g.enabled && (
                      <button
                        className="text-button danger-text"
                        onClick={() => setRevoke(g)}
                      >
                        撤销
                      </button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {data.data && !data.data.items.length && (
          <div className="empty">
            <KeyRound size={34} />
            <h3>尚未开通用户套餐</h3>
            <p>开通后，用户即可在我的订阅中导入授权节点。</p>
          </div>
        )}
      </section>
      {add && (
        <GrantForm
          close={() => setAdd(false)}
          done={() => {
            setAdd(false);
            data.refresh();
          }}
        />
      )}
      {revoke && (
        <Confirm
          title="撤销套餐授权"
          text="该用户将无法继续使用此套餐的全部节点，已导入的旧订阅也会失去节点授权。"
          run={() => api(`/admin/grants/${revoke.id}`, "DELETE")}
          close={() => setRevoke(null)}
          done={() => {
            setRevoke(null);
            data.refresh();
          }}
        />
      )}
    </>
  );
}
