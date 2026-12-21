import { useTranslation } from "react-i18next";
import { Modal } from "@/components/ui/modal";
import { useExtremeStore } from "@/stores/extreme-store";
import { NewTaskPage } from "../NewTaskPage";
import { ExtremeSettingsPage } from "../view/ExtremeSettingsPage";
import { ExtremeMcpPage } from "../view/ExtremeMcpPage";
import { ExtremePermissionsPage } from "../view/ExtremePermissionsPage";
import { MemorySettings } from "../view/MemorySettings";
import type { McpCapabilityState } from "../view/use-mcp-capabilities";
import type { Editor } from "./WorkActions";

// Embed the original editors. Their validation, credential handling, server
// checks, approvals and receipts remain the same in chat and in Settings.
export function WorkEditor({
  panel,
  setPanel,
  mcp,
  onRestore,
}: {
  panel: Editor;
  setPanel: (panel?: Editor) => void;
  mcp: McpCapabilityState;
  onRestore: (backup: string, original: string) => void;
}) {
  const { t } = useTranslation();
  const workspaceId = useExtremeStore((s) => s.workspaceId);
  const serverId = useExtremeStore((s) => s.serverId);
  const serverName = useExtremeStore((s) => s.server) ?? "";
  const connected = useExtremeStore((s) => !!s.sessionId);
  const title = useExtremeStore((s) => s.workspaces.find((w) => w.id === s.workspaceId)?.title);
  const close = () => setPanel(undefined);
  const connections = () => setPanel({ page: "mcp", tab: "connections" });
  const heading = {
    settings: t("设置"),
    permissions: t("权限"),
    memory: t("记忆"),
    "new-task": t("新建任务"),
    mcp: "MCP",
  };
  return (
    <Modal open width={960} title={heading[panel.page]} onClose={close} closeOnBackdrop={false}>
      <div className="extreme-core relative flex h-[min(65vh,660px)] min-h-0 flex-col overflow-auto">
        {panel.page === "new-task" && (
          <NewTaskPage currentServerId={serverId} initialForm={panel.form} onEntered={close} onCancel={close} />
        )}
        {panel.page === "settings" && (
          <ExtremeSettingsPage
            initialForm={panel.form}
            providerHint={panel.provider}
            onManagePermissions={() => setPanel({ page: "permissions" })}
            onManageMcp={connections}
          />
        )}
        {panel.page === "permissions" && (
          <ExtremePermissionsPage
            initialCategory={panel.tab}
            serverName={serverName}
            serverId={serverId}
            workspaceId={workspaceId}
            workspaceTitle={title || undefined}
            onManageMcp={connections}
            onRestoreBackup={(backup, original) => {
              close();
              onRestore(backup, original);
            }}
          />
        )}
        {panel.page === "memory" && <MemorySettings initialContent={panel.create} />}
        {panel.page === "mcp" && (
          <ExtremeMcpPage
            capabilities={mcp}
            initialTab={panel.tab}
            initialForm={panel.form}
            workspaceId={workspaceId}
            serverId={serverId}
            serverName={serverName}
            connected={connected}
          />
        )}
      </div>
    </Modal>
  );
}
