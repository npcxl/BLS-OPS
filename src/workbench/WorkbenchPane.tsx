import { Fragment } from "react";
import { useWorkbenchStore } from "@/stores/workbench-store";
import type { WorkbenchPane as WorkbenchPaneModel } from "@/workbench/types";
import { isLeafPane } from "@/workbench/types";
import { cn } from "@/lib/cn";
import { WorkspaceTabs } from "./WorkspaceTabs";
import { TabContent } from "./TabContent";
import { EmptyPaneState } from "./empty-pane-state";

/** Recursive split-pane renderer — spec §13, §14. */
export function WorkbenchPane({
  pane,
  split = false,
}: {
  pane: WorkbenchPaneModel;
  split?: boolean;
}) {
  const focusPane = useWorkbenchStore((s) => s.focusPane);
  const focusedPaneId = useWorkbenchStore((s) => s.focusedPaneId);

  if (!isLeafPane(pane)) {
    const vertical = pane.direction === "vertical";
    return (
      <div className={cn("flex min-h-0 min-w-0 flex-1", vertical ? "flex-col" : "flex-row")}>
        {pane.children!.map((child, index) => (
          <Fragment key={child.id}>
            {index > 0 && (
              <div
                className={cn(
                  // 分屏两侧同为实色纸面：只留一条发丝线，不画成有厚度的边框。
                  "shrink-0 bg-hairline-strong",
                  vertical ? "h-px w-full" : "h-full w-px",
                )}
              />
            )}
            <WorkbenchPane pane={child} split />
          </Fragment>
        ))}
      </div>
    );
  }

  const isFocused = !split || focusedPaneId === pane.id;

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col bg-content" onMouseDown={() => focusPane(pane.id)}>
      <WorkspaceTabs pane={pane} focused={isFocused} split={split} />
      <div className="relative min-h-0 flex-1">
        {/* No active tab also covers "the selection was cleared because the
            user switched to a module with nothing open" — otherwise the pane
            would render every tab as hidden and show a blank area. */}
        {pane.tabs.length === 0 || !pane.tabs.some((tab) => tab.id === pane.activeTabId) ? (
          <EmptyPaneState paneId={pane.id} />
        ) : (
          pane.tabs.map((tab) => {
            const active = tab.id === pane.activeTabId;
            return (
              <div
                key={tab.id}
                id={`work-panel-${pane.id}-${tab.id}`}
                role="tabpanel"
                aria-labelledby={`work-tab-${pane.id}-${tab.id}`}
                className={cn("absolute inset-0", active ? "block" : "hidden")}
                aria-hidden={active ? undefined : true}
                // `inert` keeps focusable elements (buttons, xterm's helper
                // textarea) inside inactive (hidden) tabs out of the tab order.
                // Without it a lingering focus inside an aria-hidden container
                // can hijack keyboard input from the active terminal.
                inert={!active}
              >
                <TabContent tab={tab} />
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}
