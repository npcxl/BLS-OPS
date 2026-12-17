import { useLayoutEffect, useRef, type RefObject } from "react";
import { useExtremeStore } from "@/stores/extreme-store";

export function ReconnectFocus({ chatRoot }: { chatRoot: RefObject<HTMLDivElement | null> }) {
  const serverId = useExtremeStore((s) => s.serverId);
  const workspaceId = useExtremeStore((s) => s.workspaceId);
  const sessionId = useExtremeStore((s) => s.sessionId);
  // Only restore focus when the same visible chat regains its connection.
  const previous = useRef({ serverId, workspaceId, sessionId });
  useLayoutEffect(() => {
    const before = previous.current;
    previous.current = { serverId, workspaceId, sessionId };
    if (!serverId || !sessionId || before.sessionId ||
        before.serverId !== serverId || before.workspaceId !== workspaceId) return;
    const input = chatRoot.current?.querySelector<HTMLTextAreaElement>("[data-extreme-composer] textarea");
    if (!input || input.disabled || input.closest("[inert]") || document.querySelector('[aria-modal="true"]')) return;
    input.focus({ preventScroll: true });
    input.setSelectionRange(input.value.length, input.value.length);
  }, [serverId, workspaceId, sessionId, chatRoot]);
  return null;
}
