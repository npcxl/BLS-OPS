import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { McpServerInput, McpServerView } from "@/api/types/mcp";
import { Button } from "@/components/ui/button";
import { Field, Modal, fieldClass } from "@/components/ui/modal";
import { openExternal } from "@/lib/open-external";

export function needsAuth(server: McpServerView): boolean {
  return server.transport === "http" && (server.status === "error" || server.status === "tools_error")
    && /\b(?:401|403)\b|unauthoriz|forbidden|authentication|授权/i.test(server.error ?? "");
}

function secureHost(url: string) {
  try {
    const parsed = new URL(url);
    return parsed.protocol === "https:" && !parsed.username && !parsed.password ? parsed.host : "";
  } catch {
    return "";
  }
}

export function McpAuthorization({ server, docs, onClose, onEdit, onSave }: {
  server: McpServerView;
  docs?: string;
  onClose: () => void;
  onEdit: () => void;
  onSave: (input: McpServerInput) => Promise<void>;
}) {
  const { t } = useTranslation();
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const host = secureHost(server.url);
  const token = value.trim().replace(/^Bearer(?:\s+|$)/i, "");
  const valid = Boolean(host && token && !/\s/.test(token));
  const save = async () => {
    if (busy || !valid) return;
    setBusy(true);
    setFailed(false);
    const headerName = server.headers.find((h) => h.name.toLowerCase() === "authorization")?.name;
    const headers = server.headers.filter((h) => h.name.toLowerCase() !== "authorization");
    headers.push({ name: headerName ?? "Authorization", value: `Bearer ${token}` });
    const { id, name, catalogId, binding, defaultEnabled, transport, command, args, env, url,
      enabled, tools, resources, prompts } = server;
    try {
      await onSave({ id, name, catalogId, binding, defaultEnabled, transport, command, args, env,
        url, headers, enabled, tools, resources, prompts });
    } catch {
      setFailed(true);
      setBusy(false);
    }
  };

  return (
    <Modal open title={t("配置授权")} onClose={() => { if (!busy) onClose(); }}
      footer={<>
        <Button variant="ghost" size="sm" disabled={busy} onClick={onEdit}>{t("编辑连接")}</Button>
        <Button variant="ghost" size="sm" disabled={busy} onClick={onClose}>{t("取消")}</Button>
        <Button size="sm" disabled={!valid || busy} onClick={() => void save()}>
          {busy ? t("保存中") : t("保存并连接")}
        </Button>
      </>}>
      <div className="space-y-4 text-12 leading-relaxed text-fg-muted">
        <div className="break-words font-medium text-fg">{server.name} · {host || t("请检查服务地址")}</div>
        {host && <Field label={t("访问令牌（Bearer）")} hint={t("请使用该服务签发的令牌。保存后将重新测试连接。")}>
          <input type="password" autoComplete="off" spellCheck={false} className={fieldClass}
            data-testid="mcp-access-token" value={value}
            onChange={(e) => setValue(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Enter" && !e.nativeEvent.isComposing) void save(); }} />
        </Field>}
        <p>{host ? t("如需自定义请求头，请编辑连接。仅支持网页登录的服务暂时无法在此授权。")
          : t("请在编辑连接中确认 HTTPS 服务地址。")}</p>
        {docs && secureHost(docs) && <button type="button" className="text-fg underline underline-offset-4"
          onClick={() => void openExternal(docs)}>{t("查看服务文档")}</button>}
        {failed && <div role="alert" className="text-danger">{t("授权信息保存失败，请检查系统钥匙串后重试。")}</div>}
      </div>
    </Modal>
  );
}
