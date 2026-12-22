import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { opsApi } from "@/api/ops-api";
import { ArrowUp, MessageSquare, Square } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { paneKind, paneScope, useExtremeStore, type WorkspacePane } from "@/stores/extreme-store";
import type { ModelSelection } from "./model-choice";
import { useOpsLanguage } from "./view/ops-language";
import { formatModelName } from "@/workbench/model-display";

type Message = { role: "user" | "assistant"; content: string; model?: string; interrupted?: boolean };
type Thread = { draft: string; messages: Message[]; pending?: string };

function recover(thread: Thread): Thread {
  const { draft, messages, pending } = thread;
  if (!pending) return thread;
  if (!draft) return { draft: pending, messages };
  // A second draft already exists. Keep the unfinished question local and separate.
  return { draft, messages: [...messages, { role: "user", content: pending, interrupted: true }] };
}

// Keep exchanges and drafts in memory through a panel collapse or workspace switch.
// Closing the tab or deleting its owner discards the thread.
export function useSideChatMemory() {
  const threads = useRef(new Map<string, Thread>());
  const lists = useExtremeStore(s => s.paneLists);
  useEffect(() => {
    const open = new Set(Object.entries(lists).flatMap(([owner, tabs]) =>
      tabs.filter(tab => paneKind(tab) === "sidechat").map(tab => paneScope(owner, tab))));
    for (const key of threads.current.keys()) {
      if (!open.has(key)) threads.current.delete(key);
    }
  }, [lists]);
  return threads.current;
}

export function WorkspaceSideChat({ owner, memory, selection, visible, tab = "sidechat" }: {
  owner: string;
  tab?: WorkspacePane;
  memory: Map<string, Thread>;
  selection: () => ModelSelection;
  visible: boolean;
}) {
  const l = useOpsLanguage();
  const scope = paneScope(owner, tab);
  const [thread, setThread] = useState<Thread>(() => recover(memory.get(scope) ?? { draft: "", messages: [] }));
  const { pending } = thread;
  const input = useRef<HTMLTextAreaElement>(null);
  const [answer, setAnswer] = useState("");
  const [notice, setNotice] = useState(() => memory.get(scope)?.pending
    ? l("上次回复已中断，问题已保留。", "Reply interrupted. Your question was kept.") : "");
  const current = useRef<AbortController | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  const model = selection().model;
  useLayoutEffect(() => { memory.set(scope, thread); }, [scope, memory, thread]);
  useLayoutEffect(() => () => {
    current.current?.abort();
    current.current = null;
  }, []);
  useLayoutEffect(() => {
    if (visible && follow.current && list.current) list.current.scrollTop = list.current.scrollHeight;
  }, [visible, thread.messages, pending, answer]);

  const stop = () => {
    current.current?.abort();
    current.current = null;
    setThread(recover);
    setAnswer("");
    setNotice(l("已停止，未完成的回复不会带入下一轮。", "Stopped. The partial reply will not be sent again."));
  };

  async function send() {
    const prompt = thread.draft.trim();
    const choice = selection();
    const state = useExtremeStore.getState();
    if (!visible || !prompt || !choice.model || current.current || state.workspaceId !== owner || state.paneTab !== tab) return;
    const id = crypto.randomUUID();
    const controller = new AbortController();
    current.current = controller;
    const { signal } = controller;
    const user: Message = { role: "user", content: prompt };
    const history = [...thread.messages.filter(m => !m.interrupted).slice(-20), user].map(({ role, content }) => ({ role, content }));
    follow.current = true;
    setThread(prev => ({ ...prev, draft: "", pending: prev.draft }));
    setAnswer("");
    setNotice("");
    let unlisten: (() => void) | undefined;
    let chunk = "";
    let frame = 0;
    const cancel = () => void opsApi.aiChatCancel(id).catch(() => undefined);
    const dispose = () => {
      cancelAnimationFrame(frame);
      unlisten?.();
      unlisten = undefined;
    };
    try {
      unlisten = await listen<{ taskId: string; delta: string }>("ai-chat-delta", ({ payload }) => {
        if (signal.aborted || payload.taskId !== id) return;
        chunk += payload.delta;
        if (!frame) frame = requestAnimationFrame(() => { frame = 0; if (!signal.aborted) setAnswer(chunk); });
      }).catch(() => undefined);
      if (signal.aborted) return;
      signal.addEventListener("abort", dispose);
      signal.addEventListener("abort", cancel);
      const result = await opsApi.aiChatStream(history, id, choice);
      if (signal.aborted) return;
      if (!result.content?.trim()) throw new Error("empty");
      setThread(prev => ({ draft: prev.draft, messages: [
        ...prev.messages, user, { role: "assistant", content: result.content, model: result.model || choice.model },
      ] }));
    } catch {
      if (!signal.aborted) {
        setThread(recover);
        setNotice(l("未收到完整回复，请检查模型连接。", "No complete reply. Check the model connection."));
      }
    } finally {
      signal.removeEventListener("abort", dispose);
      signal.removeEventListener("abort", cancel);
      dispose();
      if (current.current === controller) {
        current.current = null;
        setAnswer("");
      }
    }
  }

  return <section hidden={!visible} className={visible ? "flex min-h-0 flex-1 flex-col px-3 pb-3" : undefined}>
    <div className="flex items-center gap-2 border-b border-line/60 py-2 text-12 text-fg-muted">
      <MessageSquare size={15}/><span className="min-w-0 flex-1 truncate">{model ? formatModelName(model) : l("请先选择模型", "Select a model first")}</span>
      <span>{l("仅对话", "Chat only")}</span>
    </div>
    <div ref={list} className="min-h-0 flex-1 space-y-4 overflow-y-auto py-4 text-13 leading-6"
      onScroll={e => { const el = e.currentTarget; follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 48; }}>
      {!thread.messages.length && !pending && <div className="mx-auto max-w-xs space-y-2 px-2 py-8 text-center">
        <h3 className="text-15 font-medium">{l("侧边聊天", "Side chat")}</h3>
        <p className="text-12 leading-5 text-fg-muted">{l("仅发送这里最近 10 轮对话和新问题。不读取主对话，不执行命令。关闭标签后清空。", "Only the last 10 exchanges here and your question are sent. No main chat or command access. Closing the tab clears this chat.")}</p>
      </div>}
      {thread.messages.map((message, i) => <div key={i} className={message.role === "user"
        ? "ml-auto w-fit max-w-[90%] rounded-2xl bg-fg/[0.06] px-3 py-2" : "px-1"}>
        <div className="whitespace-pre-wrap break-words">{message.content}</div>
        {message.interrupted && <div className="mt-1 flex flex-wrap items-center justify-end gap-2 text-11 text-fg-muted">
          <span>{l("未完成 · 不计入上下文", "Interrupted · excluded from context")}</span>
          <Button size="xs" onClick={() => {
            setThread(prev => ({ ...prev, draft: prev.draft ? prev.draft + "\n" + message.content : message.content }));
            input.current?.focus();
          }}>{l("插入草稿", "Insert into draft")}</Button>
        </div>}
        {message.model && <div className="mt-1 text-right text-11 text-fg-muted">{formatModelName(message.model)}</div>}
      </div>)}
      {pending && <><p className="ml-auto w-fit max-w-[90%] whitespace-pre-wrap break-words rounded-2xl bg-fg/[0.06] px-3 py-2">{pending}</p>
        <p className="whitespace-pre-wrap break-words px-1">{answer || l("思考中…", "Thinking…")}</p></>}
    </div>
    {notice && <p role="status" className="pb-2 text-12 text-fg-muted">{notice}</p>}
    <form onSubmit={e => { e.preventDefault(); void send(); }}
      className="flex items-end gap-2 rounded-2xl border border-line bg-surface-1 p-2 focus-within:border-fg/40">
      <textarea ref={input} rows={2} className="min-w-0 flex-1 resize-none bg-transparent px-1 text-13 leading-5 outline-none"
        value={thread.draft} onChange={e => setThread(prev => ({ ...prev, draft: e.target.value }))}
        aria-label={l("侧边聊天输入", "Side chat input")} placeholder={l("在这里提问…", "Ask a question…")}
        onKeyDown={e => {
          e.stopPropagation();
          if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); void send(); }
        }} />
      {pending ? <Button type="button" variant="contrast" size="sm" aria-label={l("停止回复", "Stop reply")} onClick={stop}><Square size={14}/></Button>
        : <Button type="submit" variant="contrast" size="sm" aria-label={l("发送侧边消息", "Send side message")}
          disabled={!thread.draft.trim() || !model}><ArrowUp size={15}/></Button>}
    </form>
  </section>;
}
