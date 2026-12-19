import { useTranslation } from "react-i18next";
import { SidebarMenuSection } from "../TaskSidebarGroups";
import type { Automation } from "@/api/work-automation";
import { isHistory } from "./AutomationStatus";

export function AutomationMenu({ jobs, open, onSelect }: {
  jobs: Automation[]; open: boolean; onSelect: (id: string | null) => void;
}) {
  const { t } = useTranslation();
  return <SidebarMenuSection title={t("自动化任务")} open={open}
    count={jobs.filter(job => !isHistory(job)).length} onOpen={() => onSelect(null)} />;
}
