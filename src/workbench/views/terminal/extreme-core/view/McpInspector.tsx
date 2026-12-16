import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { McpServerView, McpScope } from "@/api/types/mcp";
import { opsApi } from "@/api/ops-api";
import { mcpSessionKey, useExtremeMcpSelection } from "@/stores/extreme-mcp-selection";
import { toolChoice } from "../mcp-tools";
import { bindingMatches } from "./use-mcp-capabilities";
import { useOpsLanguage } from "./ops-language";

type Context = { serverId: string | null; workspaceId: string | null };
const field = "min-w-0 rounded-md border border-line bg-surface-1 px-2 py-1 text-11 text-fg";
const action = "rounded-md bg-accent/10 px-2 py-1 text-11 text-accent hover:bg-accent/20 disabled:opacity-50";
export function draftScopeLabel(binding: McpScope, t: (key: string) => string) {
  if (binding?.scope === "onlyServer") return t("仅限服务器") + " · " + binding.serverId;
  if (binding?.scope === "onlyWorkspace") return t("仅限对话") + " · " + binding.workspaceId;
  return t("绑定：全局");
}

export function ScopePicker({
  value,
  current,
  onChange,
}: {
  value: McpScope;
  current: Context & { serverName: string };
  onChange: (value: McpScope) => void;
}) {
  const { t } = useTranslation();
  const l = useOpsLanguage();
  const { serverId, workspaceId } = current;
  const same =
    value.serverId === serverId && (value.scope !== "onlyWorkspace" || value.workspaceId === workspaceId);
  const mode = value.scope.startsWith("only") ? (same ? value.scope : "keep") : "global";
  return (
    <label className="flex flex-col gap-1 text-11">
      {l("作用范围", "Availability")}
      <select
        className={field}
        value={mode}
        onChange={(e) => {
          const scope = e.target.value as McpScope["scope"];
          onChange({
            scope,
            serverId: scope === "global" ? null : serverId,
            workspaceId: scope === "onlyWorkspace" ? workspaceId : null,
          });
        }}
      >
        {mode === "keep" && <option value="keep">{draftScopeLabel(value, t)}</option>}
        <option value="global">{t("作用范围：全局")}</option>
        <option disabled={!serverId} value="onlyServer">
          {t("仅限服务器")} · {current.serverName}
        </option>
        <option disabled={!workspaceId || !serverId} value="onlyWorkspace">
          {t("仅限对话")} · {workspaceId}
        </option>
      </select>
    </label>
  );
}

type Json = Record<string, unknown>;
function object(value: unknown): Json {
  return value && typeof value === "object" && !Array.isArray(value) ? (value as Json) : {};
}
function filePart(item: Json, index: number) {
  const v = item.resource ? object(item.resource) : item;
  const data = v.blob ?? v.data;
  const mime = String(v.mimeType || "");
  if (typeof data !== "string" || !/^[a-zA-Z0-9+/=\r\n]+$/.test(data)) return null;
  const image = /^image\/(png|jpeg|gif|webp)$/.test(mime);
  const url = "data:" + (image ? mime : "application/octet-stream") + ";base64," + data;
  return (
    <div key={index} className="py-1">
      {image && <img src={url} className="max-h-60 max-w-full rounded" alt={String(v.uri || mime)} />}
      <a
        className="text-accent underline"
        download={"mcp-" + index + (image ? "." + mime.split("/")[1] : ".bin")}
        href={url}
      >
        {String(v.uri || mime || "File")} ↓
      </a>
    </div>
  );
}
export function McpOutput({ result }: { result: Json }) {
  const parts = [result.content, result.contents, result.messages].flatMap((list) =>
    Array.isArray(list) ? list.map((entry: unknown) => object(object(entry).content ?? entry)) : [],
  );
  const text = JSON.stringify(
    result,
    (key, value) =>
      ["blob", "data"].includes(key) && typeof value === "string" && value.length > 4096 ? "[binary]" : value,
    2,
  );
  const rows = result.structuredContent;
  const records = Array.isArray(rows) ? rows.slice(0, 100).map(object) : [];
  const keys = [...new Set(records.flatMap(Object.keys))].slice(0, 12);
  return (
    <div className="max-h-72 overflow-auto rounded-md bg-surface-1 p-2 text-11">
      {parts.map(filePart)}
      {keys.length > 0 && (
        <table>
          <thead>
            <tr>
              {keys.map((k) => (
                <th className="p-1" key={k}>
                  {k}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {records.map((record, i) => (
              <tr key={i}>
                {keys.map((k) => (
                  <td className="max-w-64 truncate border-t border-line p-1" key={k}>
                    {JSON.stringify(record[k])}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <pre className="whitespace-pre-wrap break-all">
        {text.length > 64000 ? text.slice(0, 64000) + " …" : text}
      </pre>
    </div>
  );
}

type Entry = {
  method: "tools/call" | "resources/read" | "prompts/get";
  target: string;
  description?: string | null;
  schema?: unknown;
  enabled: boolean;
  readOnly?: boolean;
};
export function McpInspector({ server, serverId, workspaceId }: Context & { server: McpServerView }) {
  const l = useOpsLanguage();
  const key = mcpSessionKey(workspaceId, serverId);
  const choices = useExtremeMcpSelection((s) => s.bySession[key]);
  const choose = useExtremeMcpSelection((s) => s.setChoice);
  const [query, setQuery] = useState("");
  const [group, setGroup] = useState("");
  const [current, select] = useState<Entry>();
  const [input, setInput] = useState("{}");
  const [result, setResult] = useState<Json>();
  const [error, fail] = useState("");
  const [busy, setBusy] = useState(false);
  const [history, setHistory] = useState<{ name: string; ok: boolean; elapsed: number }[]>([]);
  const entries: Entry[] = [
    ...server.tools.map((tool) => ({
      method: "tools/call" as const,
      target: tool.name,
      description: tool.description,
      schema: tool.inputSchema,
      enabled: tool.enabled,
      readOnly: tool.readOnly,
    })),
    ...server.resources.map((r) => ({
      method: "resources/read" as const,
      target: r.uri,
      description: r.name,
      enabled: true,
    })),
    ...server.prompts.map((p) => ({
      method: "prompts/get" as const,
      target: p.name,
      description: p.description,
      schema: p.arguments,
      enabled: true,
    })),
  ];
  const visible = entries.filter(
    (e) =>
      (!group || group === (e.method === "tools/call" ? (e.readOnly ? "read" : "write") : e.method)) &&
      (e.target + " " + (e.description || "")).toLowerCase().includes(query.trim().toLowerCase()),
  );
  const available =
    server.enabled && server.status === "connected" && bindingMatches(server, serverId, workspaceId);
  async function run(entry: Entry) {
    if (!available || busy || !entry.enabled || (entry.method === "tools/call" && !entry.readOnly)) return;
    setResult(undefined);
    fail("");
    let args: Json;
    try {
      args = JSON.parse(input);
      if (!args || Array.isArray(args) || typeof args !== "object") throw Error();
    } catch {
      fail(l("请填写 JSON 对象", "Enter a JSON object"));
      return;
    }
    setBusy(true);
    const start = performance.now();
    let ok = false;
    try {
      const response = await opsApi.mcpPreview({
        id: server.id,
        method: entry.method,
        target: entry.target,
        arguments: args,
        serverId,
        workspaceId,
      });
      setResult(response);
      ok = !response.isError;
    } catch (err) {
      fail(String(object(err).message ?? err));
    } finally {
      const elapsed = Math.round(performance.now() - start);
      setHistory((list) => [{ name: entry.target, ok, elapsed }, ...list].slice(0, 20));
      setBusy(false);
    }
  }
  return (
    <section className="my-2 space-y-2 rounded-lg border border-line p-2 text-11">
      <div className="flex flex-wrap gap-2">
        <input
          className={field + " flex-1"}
          placeholder={l("搜索工具、资源或模板", "Find tools, resources or prompts")}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <select
          className={field}
          aria-label={l("分类", "Category")}
          value={group}
          onChange={(e) => setGroup(e.target.value)}
        >
          <option value="">
            {l("全部", "All")} · {visible.length}
          </option>
          <option value="read">{l("声明只读", "Declared read-only")}</option>
          <option value="write">{l("写入或未知", "Write or unknown")}</option>
          <option value="resources/read">{l("资源", "Resources")}</option>
          <option value="prompts/get">{l("提示模板", "Prompts")}</option>
        </select>
      </div>
      <p className="text-fg-muted">
        {l(
          "勾选决定本对话可用工具，仍需在输入框启用连接。点击名称查看参数与调试。",
          "Select tools for this chat. Enable the connection in the composer. Click a name to inspect it.",
        )}
      </p>
      <div className="max-h-40 overflow-y-auto">
        {visible.map((e) => {
          const id = toolChoice(server.id, e.target);
          return (
            <div className="flex items-center gap-2 py-0.5" key={e.method + e.target}>
              {e.method === "tools/call" && (
                <input
                  type="checkbox"
                  aria-label={e.target + " · " + l("本对话", "Chat")}
                  disabled={!available || !e.enabled || !workspaceId}
                  checked={e.enabled && choices?.[id] !== false}
                  onChange={(event) => choose(key, id, event.target.checked)}
                />
              )}
              <button
                type="button"
                disabled={busy}
                className="min-w-0 truncate text-left text-accent hover:underline"
                onClick={() => {
                  select(e);
                  setResult(undefined);
                  fail("");
                  setInput(
                    e.method === "prompts/get" && Array.isArray(e.schema)
                      ? JSON.stringify(
                          Object.fromEntries(e.schema.filter((a) => a?.required).map((a) => [a.name, ""])),
                          null,
                          2,
                        )
                      : "{}",
                  );
                }}
              >
                {e.target}
              </button>
              <span className="ml-auto text-fg-subtle">{e.method}</span>
            </div>
          );
        })}
      </div>
      {current && (
        <div className="space-y-1 border-t border-line pt-2">
          <strong className="break-all">{current.target}</strong>
          <p>{current.description}</p>
          {current.schema != null && (
            <pre className="max-h-32 overflow-auto whitespace-pre-wrap break-all">
              {JSON.stringify(current.schema, null, 2)}
            </pre>
          )}
          {current.method !== "resources/read" && (
            <textarea
              aria-label="JSON"
              className={field + " w-full font-mono"}
              value={input}
              disabled={busy}
              onChange={(e) => {
                setInput(e.target.value);
                setResult(undefined);
              }}
            />
          )}
          {current.method === "tools/call" && (
            <p className="text-warning">
              {l(
                "只读由服务声明，未经独立验证。写入及影响不明的调用请走对话审批。",
                "Read-only is self-declared. Use chat approvals for writes or uncertain effects.",
              )}
            </p>
          )}
          <button
            type="button"
            className={action}
            disabled={
              busy || !available || !current.enabled || (current.method === "tools/call" && !current.readOnly)
            }
            onClick={() => void run(current)}
          >
            {busy ? l("请求中…", "Requesting…") : l("确认发送并预览", "Send and preview")}
          </button>
          {!available && <p>{l("请检查连接状态与作用范围", "Check connection and scope")}</p>}
          {error && (
            <p role="alert" className="break-all text-warning">
              {error}
            </p>
          )}
          {result && <McpOutput result={result} />}
        </div>
      )}
      {history.length > 0 && (
        <details>
          <summary>
            {l("本次调试", "Debug session")} · {history.filter((h) => h.ok).length}/{history.length} ·{" "}
            {history[0].elapsed} ms
          </summary>
          {history.map((h, i) => (
            <p key={i}>
              {h.ok ? "✓" : "×"} {h.name} · {h.elapsed} ms
            </p>
          ))}
        </details>
      )}
    </section>
  );
}
