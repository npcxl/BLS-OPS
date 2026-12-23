import { hasOpenOverlay } from "@/components/ui/overlay";
import { native, nativeReady } from "./bridge";

// The AppKit field owns focus. Only the query and counts cross IPC.
// Restrict the search to already rendered text, never fetch hidden chat/log data.
let owner: { token: string; root: HTMLElement; selected?: Range; timer?: number } | undefined;

function close() {
  if (!owner) return;
  clearTimeout(owner.timer);
  const selection = window.getSelection();
  if (selection?.rangeCount && selection.getRangeAt(0) === owner.selected) selection.removeAllRanges();
  owner = undefined;
}

export function findEvent(value: string) {
  const [kind, token, version, direction, ...parts] = value.split(":");
  const session = owner;
  if (!session || token !== session.token) return;
  if (kind === "findClose") return close();
  const query = parts.join(":");
  const delta = Number(direction);
  clearTimeout(session.timer);
  session.timer = window.setTimeout(() => {
    if (owner !== session) return;
    if (!session.root.isConnected || !session.root.clientHeight) {
      void native("findEnd", { token });
      return close();
    }
    const hits: Range[] = [];
    if (query) {
      const pattern = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "giu");
      const walker = document.createTreeWalker(session.root, NodeFilter.SHOW_TEXT);
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        if (!node.parentElement || node.parentElement.closest('button,textarea,[aria-hidden="true"],[contenteditable="true"]')) continue;
        if (session.root.matches(".extreme-core-chat-content") && !node.parentElement.closest("[data-message-id]")) continue;
        for (const match of (node.nodeValue ?? "").matchAll(pattern)) {
          const range = document.createRange();
          range.setStart(node,match.index!);
          range.setEnd(node,match.index! + match[0].length);
          if (range.getClientRects().length) hits.push(range);
        }
      }
    }
    const last = hits.findIndex(r => r.startContainer === session.selected?.startContainer && r.startOffset === session.selected?.startOffset);
    const i = !hits.length ? -1 : last < 0 || !delta ? 0 : (last + delta + hits.length) % hits.length;
    const selection = window.getSelection();
    selection?.removeAllRanges();
    session.selected = hits[i];
    if (session.selected) {
      selection?.addRange(session.selected);
      session.selected.startContainer.parentElement?.scrollIntoView({block:"center",behavior:"instant"});
    }
    void native("findCount", { token, revision:Number(version), index:i+1, total:hits.length });
  }, delta ? 0 : 80);
}

export function watchFind() {
  function key(event: KeyboardEvent) {
    if (!nativeReady() || event.defaultPrevented || event.isComposing || !event.metaKey ||
        event.ctrlKey || event.shiftKey || event.altKey || event.key.toLowerCase() !== "f" || hasOpenOverlay()) return;
    if (event.target instanceof Element && event.target.closest(".xterm,.monaco-editor,.cm-editor")) return;
    const root = Array.from(document.querySelectorAll<HTMLElement>("[data-mac-log],.extreme-core-chat-content"))
      .filter(node => node.clientHeight).sort((a,b) => Number(b.matches(":hover"))-Number(a.matches(":hover")))[0];
    if (!root) return;
    event.preventDefault();
    close();
    const token = crypto.randomUUID();
    owner = { token, root };
    void native("findStart",{token}).then(ok => { if (!ok && owner?.token === token) close(); });
  }
  window.addEventListener("keydown",key);
  return () => {
    window.removeEventListener("keydown",key);
    if (owner) void native("findEnd",{token:owner.token});
    close();
  };
}
