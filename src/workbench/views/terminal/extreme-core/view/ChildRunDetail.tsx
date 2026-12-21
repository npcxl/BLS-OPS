import { UsageSource } from "./UsageSource";
import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { opsApi } from "@/api/ops-api";
import { Button } from "@/components/ui/button";
import type { DeployStep } from "../deploy-plan";
import { durationText } from "../format-time";

export type RetryChild = (step: DeployStep) => Promise<boolean>;

export function ChildRunDetail({ taskId, step, onRetry }: {
  taskId: string;
  step: DeployStep;
  onRetry?: RetryChild;
}) {
  const { t } = useTranslation();
  const [text, setText] = useState("");
  const [notice, setNotice] = useState("");
  const [steerCount, setSteerCount] = useState<number>();
  const [stopping, setStopping] = useState(false);
  const [busy, setBusy] = useState(false);
  const locked = useRef(false);
  const run = step.childRun;
  if (!run) return null;
  const live = step.state === "running" && !step.stale;
  const retryable = step.state === "failed" || step.state === "skipped" || step.stale;
  const action = async (kind: "steer" | "stop" | "retry") => {
    if (locked.current || (kind === "steer" && !text.trim())) return;
    locked.current = true;
    setBusy(true);
    setNotice("");
    try {
      const accepted = kind === "retry" ? await onRetry?.(step)
        : await opsApi.aiAgentChildControl(taskId, run.id, kind, kind === "steer" ? text.trim() : undefined);
      if (!accepted) {
        setNotice(t("请求未受理，请检查任务状态和服务器连接。"));
      } else if (kind === "stop") {
        setStopping(true);
      } else if (kind === "steer") {
        setText("");
        setSteerCount(run.activity.filter((item) => item.tool === "steer").length);
      } else setNotice(t("已发起只读重试"));
    } catch {
      setNotice(t("请求未受理，请检查任务状态和服务器连接。"));
    } finally {
      locked.current = false;
      setBusy(false);
    }
  };
  return (
    <section className="space-y-2 rounded-lg border border-line bg-surface-1 p-2 text-11" aria-label={t("子代理详情")}>
      <div className="flex flex-wrap gap-x-2 text-fg-muted">
        <span>{step.server}</span><span>{run.model}</span><span>{t("只读")}</span>
      </div>
      <p className="break-words">{run.goal}</p>
      {run.dependsOn.length > 0 && <p>{t("依赖任务")} · {run.dependsOn.join(", ")}</p>}
      <ol className="space-y-1.5 border-l border-line pl-2">
        {run.activity.map((item, i) => (
          <li key={i} className="break-words">
            <div className="flex items-baseline gap-1.5">
              <span className={item.state === "failed" ? "text-danger" : "text-fg-muted"}>
                {item.tool === "steer" ? t("已应用补充") : item.state === "running"
                  ? live ? t("执行中") : t("结果待核实")
                  : item.state === "success" ? t("已完成") : item.state === "failed" ? t("失败") : t("未执行")}
              </span>
              {item.tool !== "steer" && <span>{item.tool}</span>}
              {item.elapsedMs > 0 && <span className="ml-auto">{durationText(item.elapsedMs, t)}</span>}
            </div>
            <p>{item.title}</p>
            {item.excerpt && <pre className="mt-1 whitespace-pre-wrap break-all text-fg-muted">{item.excerpt}</pre>}
          </li>
        ))}
      </ol>
      {step.childUsage && <p className="text-fg-muted"><UsageSource child usage={step.childUsage} /> · {step.childUsage.requests} × · ↑ {step.childUsage.inputTokens} · ↓ {step.childUsage.outputTokens}</p>}
      {live && !stopping && (
        <form onSubmit={(ev) => { ev.preventDefault(); void action("steer"); }} className="space-y-1">
          <input className="w-full rounded-md border border-line bg-transparent px-2 py-1.5 text-12" disabled={busy}
            value={text} maxLength={4000} onChange={(ev) => setText(ev.target.value)}
            placeholder={t("仅补充给这个子代理")} aria-label={t("仅补充给这个子代理")} />
          <div className="flex flex-wrap justify-between gap-1">
            <Button type="button" size="xs" variant="ghost" disabled={busy} onClick={() => void action("stop")}>{t("停止子代理")}</Button>
            <Button type="submit" size="xs" disabled={busy || !text.trim()}>{t("发送补充")}</Button>
          </div>
        </form>
      )}
      {retryable && onRetry && (
        <Button type="button" size="xs" variant="ghost" disabled={busy} onClick={() => void action("retry")}>{t("仅重试此子任务")}</Button>
      )}
      <div role="status" className="text-fg-muted">
        {run.unapplied ? t("子任务已结束，有补充未生效。")
          : live && stopping ? t("正在停止…")
          : notice || (live && steerCount !== undefined && run.activity.filter((a) => a.tool === "steer").length <= steerCount
            ? t("已接收，等待子代理应用") : "")}
      </div>
    </section>
  );
}
