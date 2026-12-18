import { useState } from "react";
import { useTranslation } from "react-i18next";
import { securityApi, type Incident } from "@/api/security-center";
import { useExtremeStore } from "@/stores/extreme-store";
import { MessageSquare, Sparkles } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { dateText, label, unresolved, type SecurityCenterState } from "./use-security";

export function EventDetail({ item, center, onChat, serverName }: {
  item: Incident; center: SecurityCenterState; onChat: (entry: Incident) => void; serverName: string;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [preview, setPreview] = useState(false);
  const canChat = useExtremeStore((s) => s.serverId === item.serverId || s.workspaces.some((w) => w.serverId === item.serverId));
  const source = center.data.watches.find((w) => w.id === item.watchId && w.serverId === item.serverId);
  const active = unresolved(item);
  const delivery = item.delivery.trim().split(" ");
  const change = async (action: string) => {
    if (busy) return;
    setBusy(true);
    setError("");
    try { await securityApi.action(item.id, action); await center.refresh(); }
    catch (cause) { setError(String(cause)); }
    finally { setBusy(false); }
  };
  const canAnalyze = source?.enabled && source.ai && center.data.model;
  return <article className="min-w-0 break-words motion-safe:animate-[ops-fade_140ms_ease-out]">
    <div className="flex flex-wrap items-center gap-2">
      <h2 className="mr-auto min-w-0 text-[20px] font-semibold">{label(item.signal)}</h2>
      {canChat ? <Button variant="contrast" onClick={() => onChat(item)}>
        <MessageSquare size={14} />{t("加入对话")}
      </Button> : <span className="text-12 text-fg-muted">{t("此服务器暂无可用对话")}</span>}
    </div>
    <p role="status" className="mt-2 break-all text-13 text-fg-muted">
      {serverName} · P{item.severity} · {label(item.status)}
      {item.mutedUntil > Date.now() && " · " + t("静默至") + " " + dateText(item.mutedUntil)}
    </p>
    <div className="my-4 flex flex-wrap items-center gap-2">
      {(active ? [...(item.status === "open" ? ["ack"] : []), item.mutedUntil > Date.now() ? "unmute" : "mute", "false_positive", "closed"] : ["open"]).map((action) =>
        <Button key={action} disabled={busy} size="sm" variant="secondary" onClick={() => void change(action)}>
          {({ ack: t("认领"), mute: t("静默 1 小时"), unmute: t("恢复提醒"), false_positive: t("误报"), closed: t("关闭事件"), open: t("重新打开") } as Record<string, string>)[action]}
        </Button>)}
    </div>

    {error && <p className="text-12 text-danger" role="alert">{error}</p>}
    <dl className="my-5 grid grid-cols-[minmax(80px,18%)_minmax(0,1fr)] gap-x-4 gap-y-2 border-y border-fg/10 py-4 leading-6">
      {[
        [t("采集来源"), source?.path ?? t("原订阅已移除")],
        [t("来源 IP"), item.ip && item.ip + " · " + label(item.basis)],
        [t("访问目标"), [item.site, item.route].filter(Boolean).join(" ")],
        [t("观测时间"), dateText(item.firstSeen) + " – " + dateText(item.lastSeen)],
        [t("至少观测到"), item.count + " · " + t("近期同类事件均值") + " " + (item.baseline || t("样本不足"))],
        [t("事件编号"), item.id],
      ].filter(([, value]) => value).map(([key, value]) => <div key={key} className="contents">
        <dt className="text-fg-muted">{key}</dt><dd className="select-text break-all">{value}</dd>
      </div>)}
    </dl>
    <div className="mb-6">
      <div className="flex flex-wrap items-center gap-2 font-medium">
        <Sparkles size={15} />{t("AI 研判")}
        {canAnalyze ? <Button size="sm" variant="secondary" disabled={busy || ["running", "queued"].includes(item.aiState)}
          onClick={() => void change("analyze")}>{t("请求研判")}</Button> :
          source && <Button size="sm" variant="secondary" onClick={() => center.edit(source)}>{t("值守设置")}</Button>}
      </div>
      {item.assessment && <p className="my-2 select-text whitespace-pre-wrap text-13 leading-6">{item.assessment}</p>}
      {item.aiState && item.aiState !== "done" && <p role="status" className="my-1 text-12">{label(item.aiState)}</p>}
      {!canAnalyze && source && <p className="mt-1 text-12 text-fg-muted">
        {!source.enabled ? t("此来源已暂停") : !source.ai ? t("此来源未授权 AI") : t("请先设置默认 AI 模型")}
      </p>}
      <p className="mt-1 text-12 text-fg-muted">{t("统计和模型判断不能单独证明入侵成功，请核对原始证据。")}</p>
    </div>
    <h3 className="font-medium">{t("证据时间线")}</h3>
    <div className="mt-1 max-h-64 overflow-auto text-12">
      {item.evidence.slice().reverse().map((e, i) => <div key={i} className="border-b border-fg/10 py-1">
        <span>{dateText(e.at)} · {t("至少观测到")} {e.total}</span>
        <p className="break-all text-11 text-fg-muted">{dateText(e.slot * 1000)} {e.reference}</p>
      </div>)}
    </div>
    <p className="mt-3 break-all text-12 text-fg-muted">{t("最近投递")} · {item.delivery ? [label(delivery[0]), ...delivery.slice(1)].join(" ") : t("未触发")}</p>
    <Button size="sm" className="mt-1" aria-expanded={preview} onClick={() => setPreview(!preview)}>{t("通知预览")}</Button>
    {preview && <div className="my-2 break-all rounded-lg bg-fg/[0.04] p-2 text-12">
      <b>[BLS-OPS] {item.status === "recovered" ? "recovered" : "P" + item.severity} {item.signal}</b>
      <p>{t("服务器编号")} {item.serverId}</p>
      <p>{t("事件编号")} {item.id}</p><p>{dateText(item.lastSeen)} · ≥ {item.count}</p>
    </div>}

  </article>;
}
