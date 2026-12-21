import type { TokenUsage } from "@/api/types/agent";
import { useOpsLanguage } from "./ops-language";

export function UsageSource({ usage, child }: { usage: TokenUsage; child?: boolean }) {
  const l = useOpsLanguage();
  const reported = usage.byModel?.reduce((n, row) => row.estimated === false ? n + row.requests : n, 0) ?? 0;
  const source = !usage.requests ? l("暂无用量", "No usage yet")
    : !reported ? l("本地估算", "Estimated")
    : reported === usage.requests ? l("接口返回", "Reported")
    : l("含本地估算", "Includes estimates");
  return <>{child && l("子任务用量 · ", "Subtask usage · ")}{source}</>;
}
