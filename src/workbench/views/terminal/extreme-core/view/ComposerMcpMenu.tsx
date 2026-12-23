/**
 * 输入框底栏按来源统计可用且选中的技能和连接。
 *
 * 勾选表示允许模型使用这类能力；具体操作仍然受任务权限（只读 / 按需 /
 * 完全）与审批约束。取消过的项写进会话存储，重连、重探、返回会话都保持。
 */
import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Loader2, Plug } from "@/components/icons";
import { Checkbox } from "@/components/ui/input";
import { cn } from "@/lib/cn";
import { choiceMenu } from "@/platform/macos/controls";
import { useMcpChecks } from "../mcp-events";
import { SelectAvailableSkills, SkillChoice } from "./SkillChoice";
import { ComposerMenu } from "../ComposerMenu";
import type { McpCapabilityRow, McpCapabilityState } from "./use-mcp-capabilities";

function statusText(row: McpCapabilityRow, t: (key: string, options?: Record<string, unknown>) => string): string {
  // 绑定不匹配优先解释清楚"绑在哪"，不要只说一句不可用。
  if (row.status === "bound-away") {
    return row.bindingTarget
      ? t("仅绑定在{{target}}", { target: row.bindingTarget })
      : t("绑定目标缺失");
  }
  if (row.status === "checking") return t("检测中…");
  if (row.status === "probe-error") return t("检测失败");
  switch (row.status) {
    case "ready":
      return row.kind === "mcp"
        ? t("{{n}} 个工具", { n: row.toolCount ?? 0 })
        : t("可用");
    case "unavailable":
      return t("当前服务器不可用");
    case "disconnected":
      return t("未连接");
    case "off":
      return t("已停用");
    case "error":
      return t("连接失败");
    case "untested":
      return t("未测试");

    case "no-tools":
      return t("没有启用的工具");
    default:
      return "";
  }
}

function CapabilityRow({
  row,
  onToggle,
  onManage,
  onRetry,
  checkError,
  checking,
}: {
  row: McpCapabilityRow;
  onToggle: (on: boolean) => void;
  onManage: () => void;
  onRetry?: () => void;
  checkError?: string;
  checking?: boolean;
}) {
  const { t } = useTranslation();
  const status = statusText(row, t);
  const disabled = row.status === "bound-away";
  const hasError = row.status === "probe-error" || row.status === "error" || row.status === "no-tools" || Boolean(checkError);
  const dotClass = hasError
    ? "bg-warning"
    : row.status === "ready" && row.available
      ? "bg-success"
      : "bg-fg-subtle/40";
  return (
    <div
      title={t(row.detail)}
      onClick={(event) => {
        if ((event.target as HTMLElement).closest("button,a,input,label")) return;
        if (!disabled) onToggle(!row.enabled);
      }}
      className={cn(
        "group flex cursor-pointer items-start gap-2.5 rounded-[10px] px-2 py-1.5 transition-colors duration-150 hover:bg-fg/[0.045]",
        disabled && "cursor-default",
        !row.available && "opacity-80",
      )}
    >
      <Checkbox
        className="mt-[3px] cursor-pointer"
        checked={row.enabled}
        disabled={disabled}
        aria-label={t(row.name)}
        data-testid={`mcp-cap-${row.id}`}
        onChange={(event) => onToggle(event.target.checked)}
      />
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-1.5">
          <span
            className={cn(
              "truncate text-13 font-medium transition-colors duration-150",
              row.enabled ? "text-fg" : "text-fg-muted group-hover:text-fg",
            )}
          >
            {t(row.name)}
          </span>
          <span className="rounded-full bg-fg/[0.05] px-1.5 py-0.5 text-10 leading-[14px] font-medium text-fg-subtle">
            {t(row.source)}
          </span>
        </div>
        <div
          className={cn(
            "mt-0.5 flex flex-wrap items-center gap-1.5 text-11",
            hasError ? "text-warning" : "text-fg-subtle",
          )}
        >
          {checking ? <Loader2 size={12} className="animate-spin motion-reduce:animate-none" /> : <span aria-hidden="true" className={cn("size-1.5 shrink-0 rounded-full", dotClass)} />}
          <span className="min-w-0 truncate">{checking ? t("检测中…") : checkError ? t("检测失败") : status}</span>
          {onRetry && !checking && (row.status === "error" || row.status === "no-tools" || row.status === "untested" || checkError) && (
            <button type="button" disabled={checking} className="shrink-0 text-accent hover:underline disabled:opacity-50" onClick={onRetry}>
              {t("重新检测")}
            </button>
          )}
          {row.canEditBinding && (
            <button
              type="button"
              className="shrink-0 text-accent hover:underline"
              data-testid={`mcp-fix-binding-${row.id}`}
              onClick={onManage}
            >
              {t("修改绑定")}
            </button>
          )}
        </div>
        {row.probeHint && <p className="mt-0.5 text-11 leading-4 text-fg-muted">{t(row.probeHint)}</p>}
        {(checkError || (row.status === "error" && row.detail)) && (
          <p className="mt-1 break-words rounded-md bg-warning/[0.08] px-2 py-1 text-10 leading-4 text-fg-muted">
            {checkError || row.detail}
          </p>
        )}
      </div>
    </div>
  );
}

export function ComposerMcpMenu({
  state,
  onOpenMarket,
  onManage,
}: {
  state: McpCapabilityState;
  onOpenMarket: () => void;
  onManage: () => void;
}) {
  const { t } = useTranslation();
  const anchorRef = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const builtins = state.rows.filter((row) => row.kind === "builtin");
  const connections = state.rows.filter((row) => row.kind === "mcp");
  const checks = useMcpChecks();
  const problems = connections.filter((row) => row.status !== "off" && (
    row.status === "error" || row.status === "no-tools" || state.checkErrors?.[row.id.slice(4)]
  ));
  const otherConnections = connections.filter((row) => !problems.includes(row));
  const connectionCount = connections.filter((row) => row.enabled && row.available).length;
  const summary = t("技能 {{skills}} · MCP {{connections}}", {
    skills: state.selectedBuiltins.length, connections: connectionCount,
  });
  const renderConnection = (row: McpCapabilityRow) => {
    const id = row.id.slice(4);
    return (
      <CapabilityRow
        key={row.id}
        row={row}
        onToggle={(on) => state.toggle(row.id, on)}
        onManage={() => { setOpen(false); onManage(); }}
        checking={checks.has(id)}
        checkError={row.status === "off" ? undefined : state.checkErrors?.[id]}
        onRetry={() => void state.checkMcp?.(id)}
      />
    );
  };

  const openNativeMenu = (button: HTMLButtonElement) => {
    const uncheckedAvailable = builtins.filter((row) => row.available && !row.enabled && row.status !== "bound-away");
    const choices: Parameters<typeof choiceMenu>[1] = [];
    if (problems.length > 0) {
      choices.push({
        label: `${t("异常连接")} · ${problems.length}`,
        symbol: "exclamationmark.triangle",
        disabled: true,
        select: () => {},
      });
      for (const row of problems) {
        const id = row.id.slice(4);
        const err = row.status === "off" ? undefined : state.checkErrors?.[id];
        choices.push({
          label: t(row.name),
          subtitle: err || statusText(row, t),
          checked: row.enabled,
          symbol: "exclamationmark.triangle",
          disabled: row.status === "bound-away",
          select: () => state.toggle(row.id, !row.enabled),
        });
      }
    }
    builtins.forEach((row, index) => {
      choices.push({
        label: t(row.name),
        subtitle: statusText(row, t),
        checked: row.enabled,
        symbol: "sparkles",
        separatorBefore: index === 0 && problems.length > 0,
        disabled: row.status === "bound-away",
        select: () => state.toggle(row.id, !row.enabled),
      });
    });
    if (uncheckedAvailable.length > 0) {
      choices.push({
        label: t("全选可用技能"),
        symbol: "checkmark.circle",
        select: () => {
          for (const row of uncheckedAvailable) state.toggle(row.id, true);
        },
      });
    }
    choices.push({
      label: t("重新检测"),
      symbol: "arrow.clockwise",
      disabled: state.probing || builtins.every((row) => row.status === "disconnected"),
      select: () => (state.refreshProbe ?? state.refresh)(),
    });
    otherConnections.forEach((row, index) => {
      const id = row.id.slice(4);
      const err = row.status === "off" ? undefined : state.checkErrors?.[id];
      choices.push({
        label: t(row.name),
        subtitle: err || statusText(row, t),
        checked: row.enabled,
        symbol: "puzzlepiece.extension",
        separatorBefore: index === 0,
        disabled: row.status === "bound-away",
        select: () => state.toggle(row.id, !row.enabled),
      });
    });
    choices.push({
      label: state.checkingMcp ? t("检测中…") : t("检测连接"),
      symbol: "network",
      separatorBefore: otherConnections.length === 0,
      disabled: state.checkingMcp,
      select: () => void state.checkMcp?.(),
    });
    choices.push({
      label: t("打开 MCP 市场"),
      symbol: "storefront",
      separatorBefore: true,
      select: onOpenMarket,
    });
    choices.push({
      label: t("管理连接"),
      symbol: "gearshape",
      select: onManage,
    });
    return choiceMenu(button, choices, () => setOpen(true));
  };

  return (
    <>
      <button
        ref={anchorRef}
        type="button"
        data-testid="composer-mcp"
        aria-label={t("技能与 MCP")}
        title={summary}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => {
          if (!open && anchorRef.current && openNativeMenu(anchorRef.current)) return;
          setOpen((value) => !value);
        }}
        className={cn(
          "flex h-6 min-w-0 items-center gap-1 rounded-full px-2 text-10 transition-colors duration-[120ms] ease-out focus-visible:outline-2 focus-visible:outline-accent",
          problems.length > 0 || state.probeFailed || state.serversError
            ? "bg-warning/10 text-warning hover:bg-warning/15"
            : state.enabledCount > 0
            ? "bg-accent/10 text-accent hover:bg-accent/15"
            : "text-fg-subtle hover:bg-surface-hover hover:text-fg",
        )}
      >
        {state.probing || state.checkingMcp || checks.size > 0 ? <Loader2 size={12} className="animate-spin motion-reduce:animate-none" /> : <Plug size={11} />}
        <span className="truncate tabular-nums">{summary}</span>
        {(state.probeFailed || state.serversError) && <span className="shrink-0" role="status">· {state.serversError ? t("读取失败") : t("检测失败")}</span>}
        {problems.length > 0 && <span className="shrink-0" role="status">· {t("{{n}} 项异常", { n: problems.length })}</span>}
      </button>

      <ComposerMenu
        open={open}
        onClose={() => setOpen(false)}
        anchor={anchorRef.current}
        label={t("技能与 MCP")}
        opaque
      >
        <div
          className="select-menu max-h-[min(440px,60vh)] overflow-y-auto px-1 pb-1 pt-1"
          role="group"
          aria-label={t("技能与 MCP")}
        >
          {state.serversError && (
            <div className="flex flex-wrap items-center gap-2 px-2 py-1.5 text-10 text-warning">
              <span className="min-w-0 break-words">
                {t("MCP 连接读取失败：{{error}}", { error: state.serversError })}
              </span>
              <button type="button" className="text-accent hover:underline" onClick={() => state.refresh()}>
                {t("重试")}
              </button>
            </div>
          )}
          {problems.length > 0 && (
            <div className="mb-1 rounded-lg bg-warning/[0.05] py-1">
              <div className="px-2 text-11 font-medium text-warning">{t("异常连接")} · {problems.length}</div>
              {problems.map(renderConnection)}
            </div>
          )}
          <div className="flex items-center justify-between px-2 pb-1 pt-0.5">
            <span className="text-10 font-medium text-fg-subtle">
              {t("技能")} · {state.selectedBuiltins.length}
            </span>
            <span className="flex items-center gap-1.5">
              <SelectAvailableSkills rows={builtins} toggle={state.toggle} />
              {state.probing && <span className="text-10 text-fg-subtle">{t("检查环境…")}</span>}
              <button
                type="button"
                className="rounded-md px-1.5 py-0.5 text-10 font-medium text-fg-subtle transition-colors hover:bg-fg/[0.06] hover:text-fg"
                disabled={state.probing || builtins.every((row) => row.status === "disconnected")}
                onClick={state.refreshProbe ?? state.refresh}
              >
                {t("重新检测")}
              </button>
            </span>
          </div>
          <p className="px-2 pb-1 text-10 leading-4 text-fg-muted">
            {t("部分技能共用命令工具。勾选只影响工具选择，操作仍受会话权限限制。")}
          </p>
          {state.probeFailed && <p role="status" className="px-2 py-1 text-11 text-warning">{t("环境检测失败，基础技能仍可使用。请重新检测。")}</p>}
          {builtins.map((row) => <SkillChoice key={row.id} row={row} toggle={state.toggle} compact />)}

          <div className="mt-1.5 flex items-center justify-between border-t border-line/60 px-2 pb-1 pt-2 text-10 font-medium text-fg-subtle">
            <span>{t("外接 MCP")} · {t("{{n}} 个工具", { n: state.selectedToolNames.length })}</span>
            <button
              type="button"
              disabled={state.checkingMcp}
              className="rounded-md px-1.5 py-0.5 text-10 font-medium text-fg-subtle transition-colors hover:bg-fg/[0.06] hover:text-fg disabled:opacity-50"
              onClick={() => void state.checkMcp?.()}
            >
              {state.checkingMcp ? t("检测中…") : t("检测连接")}
            </button>
          </div>
          {state.serversLoading && (
            <p className="px-2 py-1.5 text-10 text-fg-subtle" data-testid="mcp-loading">
              {t("正在加载 MCP 连接…")}
            </p>
          )}
          {!state.serversLoading && !state.serversError && connections.length === 0 ? (
            <p className="px-2 py-1.5 text-10 text-fg-subtle">
              {t("还没有连接。先从市场添加一个，或自定义远程 / 本地服务。")}
            </p>
          ) : (
            otherConnections.map(renderConnection)
          )}
        </div>
        <div className="flex items-center justify-between gap-2 border-t border-line/60 px-2 py-1.5">
          <button
            type="button"
            data-testid="mcp-open-market"
            className="rounded-lg px-2 py-1 text-11 font-medium text-fg-muted transition-colors hover:bg-fg/[0.06] hover:text-fg"
            onClick={() => {
              setOpen(false);
              onOpenMarket();
            }}
          >
            {t("打开 MCP 市场")}
          </button>
          <button
            type="button"
            data-testid="mcp-manage"
            className="rounded-lg px-2 py-1 text-11 font-medium text-fg-muted transition-colors hover:bg-fg/[0.06] hover:text-fg"
            onClick={() => {
              setOpen(false);
              onManage();
            }}
          >
            {t("管理连接")}
          </button>
        </div>
      </ComposerMenu>
    </>
  );
}
