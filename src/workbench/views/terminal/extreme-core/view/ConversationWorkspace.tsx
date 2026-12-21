import type { ComponentProps } from "react";
import { paneKind, paneScope, useExtremeStore } from "@/stores/extreme-store";
import { WorkspacePanel } from "../WorkspacePanel";
import { WorkspaceDocker } from "../WorkspaceDocker";
import { WorkspaceSideChat } from "../WorkspaceSideChat";
import { WorkspaceSql } from "../WorkspaceSql";
import { BrowserPane } from "../BrowserPane";
import { LogsPane } from "../LogsPane";
import { ManualTerminal } from "../ManualTerminal";
import { activeLogFor, useLogStreamStore } from "../log-stream-store";

type Props = Omit<ComponentProps<typeof WorkspacePanel>, "sideChat" | "sql" | "docker" | "manual" | "logs" | "browser"> & {
  workspaceId: string | null;
  serverId: string | null;
  suspended: boolean;
  sideChatMemory: ComponentProps<typeof WorkspaceSideChat>["memory"];
  selectionFromStore: ComponentProps<typeof WorkspaceSideChat>["selection"];
  openSql: ComponentProps<typeof WorkspaceSql>["onOpen"];
  browserDrafts: Map<string, string>;
  pickerOpen: boolean;
  closePicker: () => void;
};

/** Subscribe to the selected tab only. Browser typing and log frames should not invalidate chat. */
export function ConversationWorkspace({
  workspaceId, serverId, suspended, sideChatMemory, selectionFromStore, openSql,
  browserDrafts, pickerOpen, closePicker, ...panel
}: Props) {
  const { tab: paneTab, tabs: openTabs, sessionId, serverName: server } = panel;
  const activeTool = paneKind(paneTab);
  const scope = workspaceId ? paneScope(workspaceId, paneTab) : "";
  const browserUrl = useExtremeStore(s => s.browserByWorkspace[scope]);
  const setBrowserUrl = useExtremeStore(s => s.setBrowserUrl);
  const savedSource = useExtremeStore(s => s.logSourceByWorkspace[scope]);
  const setLogSource = useExtremeStore(s => s.setLogSource);
  const liveSource = useLogStreamStore(s => activeTool === "logs" ? activeLogFor(s, scope)?.source : undefined);
  return (
    <WorkspacePanel {...panel}
      sideChat={workspaceId && openTabs.filter(id => paneKind(id) === "sidechat").map(id =>
        <WorkspaceSideChat key={paneScope(workspaceId, id)} owner={workspaceId} tab={id} memory={sideChatMemory}
          selection={selectionFromStore} visible={paneTab === id && !suspended} />)}
      sql={workspaceId && openTabs.filter(id => paneKind(id) === "sql").map(id =>
        <WorkspaceSql key={paneScope(workspaceId, id)} visible={paneTab === id && !suspended} onOpen={openSql} />)}
      docker={workspaceId && openTabs.filter(id => paneKind(id) === "docker").map(id =>
        <WorkspaceDocker key={JSON.stringify([workspaceId, serverId, sessionId, id])} tab={id} visible={paneTab === id && !suspended}
          owner={workspaceId} server={server ?? ""} serverId={serverId} sessionId={sessionId} />)}
      logs={
        workspaceId ? (
          <LogsPane
            key={scope}
            workspaceId={scope}
            serverId={serverId}
            sessionId={sessionId}
            source={savedSource ?? liveSource ?? null}
            pickerOpen={pickerOpen}
            onClosePicker={closePicker}
            onChoose={(source) => {
              setLogSource(scope, source);
            }}
          />
        ) : null
      }
      browser={
        workspaceId ? (
          <BrowserPane
            key={scope}
            workspaceId={scope}
            url={browserUrl ?? null}
            drafts={browserDrafts}
            suspended={suspended || activeTool !== "browser"}
            onUrlChange={(url) => {
              if (useExtremeStore.getState().paneLists[workspaceId]?.includes(paneTab)) setBrowserUrl(scope, url);
            }}
          />
        ) : null
      }
      manual={<ManualTerminal key={scope} workspaceId={scope} sessionId={sessionId} />}
    />
  );
}
