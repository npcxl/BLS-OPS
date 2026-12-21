import { useRef, useState } from "react";
import type { IconComponent } from "@/components/icons";
import { ArrowUp, Check, FolderOpen, Globe, MoreHorizontal, Search, X } from "@/components/icons";
import { cn } from "@/lib/cn";
import type { ExtremeAttachment, WorkspaceTool } from "@/stores/extreme-store";
import { FileKindIcon } from "./FileKindIcon";
import { normalizeBrowserAddress } from "./browser-address";
import type { WorkspaceTarget } from "./RemoteWorkspacePanel";
import { useOpsLanguage } from "./view/ops-language";

export type WorkspaceShortcut = { id: WorkspaceTool; icon: IconComponent; label: string };

const FAVORITES = "bls-ops.workspace-shortcuts.v1";
const defaults: WorkspaceTool[] = ["sidechat", "terminal", "browser", "files"];

function readFavorites(): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(FAVORITES) ?? "null");
    if (Array.isArray(saved)) return [...new Set(saved.filter(id => typeof id === "string"))];
  } catch { /* Use defaults when local storage is unavailable. */ }
  return defaults;
}

export function WorkspaceNewTab({ items, query, onQuery, onChoose, attachments, onPreview, sessionId, onAddress }: {
  items: WorkspaceShortcut[];
  query: string;
  onQuery: (text: string) => void;
  onChoose: (id: WorkspaceTool) => void;
  attachments: ExtremeAttachment[];
  onPreview: (id: string) => void;
  sessionId: string | null;
  onAddress?: (target: WorkspaceTarget) => Promise<boolean>;
}) {
  const l = useOpsLanguage();
  const input = useRef<HTMLInputElement>(null);
  const [editing, setEditing] = useState(false);
  const [pinned, setPinned] = useState(readFavorites);
  const [unsaved, setUnsaved] = useState(false);
  const save = (next: string[]) => {
    setPinned(next);
    try {
      localStorage.setItem(FAVORITES, JSON.stringify(next));
      setUnsaved(false);
    } catch { setUnsaved(true); }
  };
  const choose = (id: WorkspaceTool) => {
    if (!editing) onChoose(id);
    else save(pinned.includes(id) ? pinned.filter(item => item !== id) : [...pinned, id]);
  };
  const [pending, setPending] = useState(false);
  const [failed, setFailed] = useState(false);
  const text = query.trim();
  const key = text.toLowerCase();
  const matches = items.filter(item => (item.label + " " + item.id).toLowerCase().includes(key));
  if (!editing && !text) {
    const rank = (id: WorkspaceTool) => pinned.includes(id) ? pinned.indexOf(id) : pinned.length;
    matches.sort((a, b) => rank(a.id) - rank(b.id));
  }
  const files = text ? attachments.filter(file => file.name.toLowerCase().includes(key)) : [];
  // Do not interpret filenames like nginx.conf as network destinations.
  const url = /^https?:\/\//i.test(text) ? normalizeBrowserAddress(text) : null;
  const path = /^\/(?!\/)/.test(text) && !/[\x00-\x1f]/.test(text) ? text : null;
  const placeholder = l("搜索工具、附件或输入路径、网址", "Search tools or attachments, enter a path or URL");
  const change = (value: string) => {
    setFailed(false);
    onQuery(value);
  };
  const visit = async () => {
    if (!onAddress || pending || (!url && !(path && sessionId))) return;
    setPending(true);
    setFailed(false);
    try {
      const opened = await onAddress(url ? { kind: "website", url }
        : { kind: "directory", path: path!, sessionId: sessionId! });
      setFailed(!opened);
    } catch {
      setFailed(true);
    } finally {
      setPending(false);
    }
  };
  const submit = () => {
    if (pending || !text || editing) return;
    if (url || path) void visit();
    else if (matches.length) onChoose(matches[0].id);
    else if (files.length) onPreview(files[0].id);
  };
  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-y-auto px-4 py-5">
      <div className="mx-auto my-auto w-full max-w-lg space-y-5 text-13 text-fg">
        <div className="flex items-center gap-2 rounded-full border border-line bg-surface-1 px-3.5 py-2.5 shadow-sm transition-colors focus-within:border-fg/40">
          <Search className="shrink-0 text-fg-muted" size={16} />
          <input ref={input} autoFocus type="text" aria-label={placeholder} placeholder={placeholder}
            disabled={editing} autoComplete="off" spellCheck={false} value={query} readOnly={pending}
            className="min-w-0 flex-1 bg-transparent text-13 outline-none placeholder:text-fg-subtle"
            onChange={e => change(e.target.value)}
            onKeyDown={e => {
              if (e.nativeEvent.isComposing) return;
              if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); submit(); }
              if (e.key === "Escape" && query) { e.preventDefault(); e.stopPropagation(); if (!pending) change(""); }
            }} />
          {query && <button type="button" className="rounded-full p-1 text-fg-muted hover:bg-fg/10"
            aria-label={l("清空搜索", "Clear search")} disabled={pending} onClick={() => { change(""); input.current?.focus(); }}>
            <X size={14} />
          </button>}
        </div>
        {(url || path) && onAddress ? (
          <button type="button" disabled={pending || (!!path && !sessionId)} onClick={() => void visit()}
            className="flex w-full items-center gap-2 rounded-xl bg-fg/[0.045] px-3 py-3 text-left hover:bg-fg/[0.075] disabled:text-fg-muted">
            {url ? <Globe size={16} /> : <FolderOpen size={16} />}
            <span className="min-w-0 flex-1 truncate">{pending ? l("正在打开…", "Opening…")
              : url ? l("在内置浏览器打开", "Open in browser") + " · " + new URL(url).host
              : !sessionId ? l("请先连接服务器", "Connect to the server first") : l("打开远程路径", "Open remote path")}</span>
            <ArrowUp className="rotate-45" size={15} />
          </button>
        ) : <>
          {!!matches.length && <section>
            <div className="mb-2.5 flex flex-wrap items-center gap-1.5 text-12 font-medium text-fg-muted">
              {editing ? l("选择常用入口", "Customize shortcuts") : l("打开", "Open")}
              <span className="mr-auto tabular-nums text-fg-subtle">{editing ? matches.filter(i => pinned.includes(i.id)).length : matches.length}</span>
              {!text && (editing ? <>
                <button type="button" className="rounded-md px-2 py-1 hover:bg-fg/5" onClick={() => save(defaults)}>{l("恢复默认", "Reset")}</button>
                <button type="button" className="rounded-md bg-fg/5 px-2 py-1 text-fg hover:bg-fg/10" onClick={() => setEditing(false)}>{l("完成", "Done")}</button>
              </> : <button type="button" className="rounded-md px-2 py-1 hover:bg-fg/5 hover:text-fg"
                aria-label={l("自定义常用入口", "Customize shortcuts")} title={l("自定义常用入口", "Customize shortcuts")}
                onClick={() => { change(""); setEditing(true); }}><MoreHorizontal size={16}/></button>)}
            </div>
            {unsaved && <p role="status" className="mb-2 text-12 text-warning">{l("本机偏好保存失败，当前页仍可使用。", "Preferences could not be saved. Changes apply to this page only.")}</p>}
            <div className="grid grid-cols-2 gap-2">
              {matches.map(({ id, label, icon: Icon }) => {
                const favorite = pinned.includes(id);
                const featured = !editing && !text && favorite;
                return <button key={id} type="button" onClick={() => choose(id)} title={label}
                  aria-pressed={editing ? favorite : undefined}
                  className={cn("flex min-w-0 cursor-pointer gap-2 rounded-xl text-left transition-colors hover:bg-fg/[0.085] focus-visible:outline-2 focus-visible:outline-accent motion-safe:active:scale-[.98]",
                    featured ? "flex-col bg-fg/[0.045] px-3.5 py-3" : "items-center px-2.5 py-2.5",
                    editing && favorite && "bg-fg/[0.065]")}>
                  <Icon size={featured ? 17 : 15} className="shrink-0" />
                  <span className="flex min-w-0 max-w-full items-center gap-2">
                    <span className="truncate">{label}</span>
                  </span>
                  {editing && favorite && <Check className="ml-auto shrink-0" size={14}/>}
                </button>;
              })}
            </div>
          </section>}
          {!!files.length && <section className="space-y-1">
            <h3 className="text-12 text-fg-muted">{l("当前对话附件", "Attachments in this chat")}</h3>
            {files.map(file => <button key={file.id} type="button" onClick={() => onPreview(file.id)}
              className="flex w-full items-center gap-2 rounded-lg p-2 text-left hover:bg-fg/5">
              <FileKindIcon name={file.name} size={16} /><span className="truncate">{file.name}</span>
            </button>)}
          </section>}
          {!matches.length && !files.length && <p role="status" className="text-center text-12 leading-5 text-fg-muted">
            {l("未找到工具或附件。可输入以 / 开头的远程路径，或 http://、https:// 网址。", "No matching tool or attachment. Enter an absolute remote path or an HTTP(S) URL.")}
          </p>}
        </>}
        {failed && <p role="alert" className="text-12 text-danger">{l("打开失败，请检查路径和连接。", "Could not open the path. Check the path and connection.")}</p>}
      </div>
    </div>
  );
}
