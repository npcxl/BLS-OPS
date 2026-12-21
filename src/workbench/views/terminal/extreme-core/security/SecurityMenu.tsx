import { useTranslation } from "react-i18next";
import { ShieldCheck } from "@/components/icons";
import { SidebarMenuSection } from "../TaskSidebarGroups";
import type { Watch } from "@/api/security-center";

export function SecurityMenu({ watches, open, onSelect }: {
  watches: Watch[]; open: boolean; onSelect: (id: string | null) => void;
}) {
  const { t } = useTranslation();
  return <SidebarMenuSection icon={<ShieldCheck size={16} />} title={t("安全中心")} open={open} count={watches.length} onOpen={() => onSelect(null)} />;
}
