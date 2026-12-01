import { useState } from "react";
import catalog from "../../../protocol/node-options.json";
import { Field, Toggle } from "../network";
export type NodeOptions = Record<string, unknown>;
type Definition = {
  key: string;
  label: string;
  protocols: string[];
  kind: string;
  default: unknown;
  options?: unknown[];
  min?: number;
  max?: number;
  internal?: boolean;
  when?: Record<string, unknown[]>;
};
export const newProtocols = catalog.protocols;
export function protocolLabel(protocol: string) {
  return protocol === "anytls"
    ? "AnyTLS"
    : protocol === "shadowsocks"
      ? "Shadowsocks"
      : newProtocols.find((p) => p.id === protocol)?.label || protocol;
}
export function nodeDefaultMode(protocol: string) {
  return ["socks", "snell", "shadowtls"].includes(protocol)
    ? "none"
    : "self_signed";
}
function Headers({
  value,
  set,
}: {
  value: unknown;
  set: (v: unknown) => void;
}) {
  const [text, setText] = useState(JSON.stringify(value, null, 2));
  return (
    <textarea
      rows={3}
      value={text}
      spellCheck={false}
      onChange={(e) => {
        const raw = e.target.value;
        setText(raw);
        try {
          const v = JSON.parse(raw || "{}");
          if (!v || Array.isArray(v) || typeof v !== "object") throw Error();
          e.target.setCustomValidity("");
          set(v);
        } catch {
          e.target.setCustomValidity("请填写有效的 JSON 请求头对象");
        }
      }}
    />
  );
}
export function NodeProtocolOptions({
  protocol,
  options,
  mode,
  update,
}: {
  protocol: string;
  options: NodeOptions;
  mode: string;
  update: (v: NodeOptions) => void;
}) {
  const definitions = (catalog.fields as Definition[]).filter((f) =>
    f.protocols.includes(protocol),
  );
  const current = (key: string) =>
    options[key] ?? definitions.find((f) => f.key === key)?.default;
  const xray =
    ["xhttp", "mkcp"].includes(String(current("transport"))) ||
    (protocol === "vless" && current("vless_auth") !== "none");
  const singboxOnly = [
    "packet_encoding",
    "tls_handshake_timeout",
    "max_early_data",
    "early_data_header_name",
    "global_padding",
    "authenticated_length",
    "multiplex",
    "multiplex_protocol",
    "multiplex_padding",
    "multiplex_connections",
  ];
  const fields = definitions.filter(
    (f) =>
      !f.internal &&
      !(xray && singboxOnly.includes(f.key) && current(f.key) === f.default) &&
      !(
        f.key === "fingerprint" &&
        (current("transport") === "quic" ||
          (mode === "none" && protocol !== "shadowtls"))
      ) &&
      (!f.key.startsWith("reality_") || mode === "reality") &&
      (!f.when ||
        Object.entries(f.when).every(([k, values]) =>
          values.includes(current(k)),
        )),
  );
  const render = (f: Definition) => {
    const v = current(f.key),
      set = (v: unknown) => update({ ...options, [f.key]: v });
    if (f.kind === "bool")
      return <Toggle key={f.key} label={f.label} on={Boolean(v)} set={set} />;
    return (
      <Field key={f.key} label={f.label}>
        {f.kind === "select" ? (
          <select value={String(v)} onChange={(e) => set(e.target.value)}>
            {f.options?.map((v) => (
              <option key={String(v)} value={String(v)}>
                {String(v) || "默认 / 无"}
              </option>
            ))}
          </select>
        ) : f.kind === "headers" ? (
          <Headers value={v} set={set} />
        ) : (
          <input
            type={
              f.kind === "number"
                ? "number"
                : f.kind === "secret"
                  ? "password"
                  : "text"
            }
            min={f.min}
            max={f.max}
            step={1}
            autoComplete="off"
            value={String(v ?? "")}
            placeholder={f.kind === "secret" ? "留空保留已保存的值" : undefined}
            onChange={(e) =>
              set(f.kind === "number" ? Number(e.target.value) : e.target.value)
            }
          />
        )}
      </Field>
    );
  };
  const main = [
    "transport",
    "vless_auth",
    "xhttp_mode",
    "kcp_mask",
    "kcp_header",
    "kcp_secret",
    "transport_host",
    "transport_path",
    "service_name",
    "flow",
    "security",
    "up_mbps",
    "down_mbps",
    "obfs",
    "obfs_password",
    "congestion_control",
    "snell_version",
    "snell_mode",
    "snell_obfs",
    "snell_host",
    "psk",
    "handshake_server",
    "handshake_port",
    "strict_mode",
    "inner_method",
    "naive_quic",
    "reality_server",
    "reality_port",
    "reality_private_key",
    "reality_short_id",
  ];
  return (
    <>
      <div className="form-section-label">
        {protocolLabel(protocol)} 配置 ·{" "}
        {["xhttp", "mkcp"].includes(String(current("transport"))) ||
        (protocol === "vless" && current("vless_auth") !== "none")
          ? "Xray"
          : "sing-box"}
      </div>
      <div className="form-columns">
        {fields.filter((f) => main.includes(f.key)).map(render)}
      </div>
      {mode === "reality" && Boolean(options.reality_public_key) && (
        <Field label="REALITY 公钥">
          <input value={String(options.reality_public_key)} readOnly />
        </Field>
      )}
      <details className="padding-editor">
        <summary>高级选项</summary>
        <div className="form-columns">
          {fields.filter((f) => !main.includes(f.key)).map(render)}
        </div>
      </details>
    </>
  );
}
