import { useTranslation } from "react-i18next";
import { Workflow } from "@/components/icons";
import { SidebarMenuSection } from "../TaskSidebarGroups";
import type { Automation } from "@/api/work-automation";

export function AutomationMenu({ jobs, open, onSelect }: {
  jobs: Automation[]; open: boolean; onSelect: (id: string | null) => void;
}) {
  const { t } = useTranslation();
  return <SidebarMenuSection icon={<Workflow size={16} />} title={t("自动化任务")} open={open}
    count={jobs.length} onOpen={() => onSelect(null)} />;
}
