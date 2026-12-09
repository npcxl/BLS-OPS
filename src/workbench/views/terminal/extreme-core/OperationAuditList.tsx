import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { opsApi } from "@/api/ops-api";
import type { AgentOperationRecord } from "@/api/types/agent";
import { cn } from "@/lib/cn";

const STATUS_LABEL: Record<string, string> = {
  intent: "已计划",
  approved: "已批准",
  sent: "已发出",
  executed: "已执行",
  verified: "已核实",
  failed: "失败",
  pending_verify: "待核实",
  rejected: "已拒绝",
  unexecuted: "未执行",
  cancelled: "已取消",
};

const STATUS_TONE: Record<string, string> = {
  verified: "text-success",
  executed: "text-success",
  failed: "text-danger",
  pending_verify: "text-warning",
  sent: "text-fg-muted",
};

const PERMISSION_LABEL: Record<string, string> = {
  readonly: "只读",
  ask: "按需确认",
  full: "完全访问",
};

const TARGET_LABEL: Record<string, string> = {
  file: "文件",
  service: "服务",
  container: "容器",
  command: "命令",
  unknown: "未知",
};

const APPROVAL_LABEL: Record<string, string> = {
  allow: "允许",
  deny: "拒绝",
};

function parseJson(raw: string | null | undefined): Record<string, unknown> | null {
  if (!raw) return null;
  try {
    const value = JSON.parse(raw);
    return value && typeof value === "object" ? (value as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

function shortId(id: string): string {
  return id.length > 8 ? id.slice(-8) : id;
}

/**
 * 一条任务的写操作审计链：按 `operation_id` 展示目标、审批、状态、备份与证据。
 *
 * 记录是旁路，读不到时只隐藏这一段，不影响任务历史本身。
 */
export function OperationAuditList({ taskId }: { taskId: string }) {
  const { t } = useTranslation();
  const [records, setRecords] = useState<AgentOperationRecord[]>([]);

  useEffect(() => {
    let alive = true;
    setRecords([]);
    void Promise.resolve()
      .then(() => opsApi.aiAgentOperationList(taskId))
      .then((list) => {
        if (alive) setRecords(list);
      })
      .catch(() => {
        if (alive) setRecords([]);
      });
    return () => {
      alive = false;
    };
  }, [taskId]);

  const rows = useMemo(
    () =>
      records.map((record) => {
        const intent = parseJson(record.intentJson);
        const approval = parseJson(record.approvalJson);
        const evidence = parseJson(record.evidenceJson);
        return {
          record,
          permission: typeof intent?.permission === "string" ? intent.permission : "",
          decision: typeof approval?.decision === "string" ? approval.decision : "",
          evidence: typeof evidence?.firstLine === "string" ? evidence.firstLine : "",
        };
      }),
    [records],
  );

  if (rows.length === 0) return null;

  return (
    <section
      data-testid="operation-audit-list"
      className="space-y-1.5 rounded-xl border border-line/60 bg-surface-1/60 px-3 py-2"
    >
      <header className="flex items-center gap-2 text-11 text-fg-muted">
        <span className="font-medium text-fg">{t("写操作审计")}</span>
        <span className="text-fg-subtle">{t("{{n}} 条", { n: rows.length })}</span>
      </header>
      <ul className="space-y-1">
        {rows.map(({ record, permission, decision, evidence }) => (
          <li key={record.id} className="rounded-lg bg-surface-2/60 px-2 py-1.5 text-11">
            <div className="flex flex-wrap items-center gap-1.5">
              <span
                className={cn(
                  "shrink-0",
                  STATUS_TONE[record.status] ?? "text-fg-muted",
                )}
              >
                {t(STATUS_LABEL[record.status] ?? record.status)}
              </span>
              <span className="min-w-0 flex-1 truncate text-fg" title={record.targetKey}>
                {record.targetKey || t("未知目标")}
              </span>
              <span className="shrink-0 text-10 text-fg-subtle">
                {t(TARGET_LABEL[record.targetKind] ?? "未知")}
              </span>
              {permission && (
                <span className="shrink-0 text-10 text-fg-subtle">
                  {t("权限：{{mode}}", {
                    mode: t(PERMISSION_LABEL[permission] ?? permission),
                  })}
                </span>
              )}
            </div>
            <div className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-10 text-fg-subtle">
              <span title={record.id}>{t("操作 {{id}}", { id: shortId(record.id) })}</span>
              {decision && (
                <span>
                  {t("审批：{{decision}}", {
                    decision: t(APPROVAL_LABEL[decision] ?? decision),
                  })}
                </span>
              )}
              {record.backupRef && (
                <span className="truncate" title={record.backupRef}>
                  {t("备份：{{path}}", { path: record.backupRef })}
                </span>
              )}
              {evidence && (
                <span className="truncate" title={evidence}>
                  {t("证据：{{text}}", { text: evidence })}
                </span>
              )}
              <span>{new Date(record.createdAt).toLocaleString()}</span>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
