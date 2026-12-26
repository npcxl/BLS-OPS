import { useEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, Database, Folder, FolderOpen, Plus } from "@/components/icons";
import type { DbEngine } from "@/api/types/database";
import { DbEngineIcon } from "../../database/DbEngineIcon";
import { engineLabel } from "./DatabaseBrand";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";

export type SidebarSection = "pinned" | "tasks";

const SERVER_GROUPS_KEY = "bls-ops.extreme-server-groups.v1";

/** 筛选时默认展开匹配的服务器，临时折叠不改变全部列表的偏好。 */
export function useServerFolds(currentId: string | null, serverKey: string, filter: string) {
  const [saved, setSaved] = useState<Set<string>>(() => {
    try { return new Set(JSON.parse(localStorage.getItem(SERVER_GROUPS_KEY) ?? "[]")); }
    catch { return new Set(); }
  });
  const [temporary, setTemporary] = useState<Set<string>>(() => new Set());
  const previousId = useRef(currentId);
  useEffect(() => { setTemporary(new Set()); }, [filter]);
  useEffect(() => {
    if (previousId.current === currentId) return;
    previousId.current = currentId;
    const reveal = (prev: Set<string>) => {
      if (!prev.has(serverKey)) return prev;
      const next = new Set(prev);
      next.delete(serverKey);
      return next;
    };
    setSaved(reveal);
    setTemporary(reveal);
  }, [currentId, serverKey]);
  useEffect(() => {
    try { localStorage.setItem(SERVER_GROUPS_KEY, JSON.stringify([...saved])); }
    catch { /* Keep in memory. */ }
  }, [saved]);

  const toggle = (key: string) => {
    const update = filter === "all" ? setSaved : setTemporary;
    update((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };
  return { folded: filter === "all" ? saved : temporary, toggle };
}

export function useSectionFold(section: SidebarSection) {
  const key = `bls-ops.extreme-sidebar-${section}-folded.v1`;
  const [saved, setSaved] = useState(() => {
    try { return localStorage.getItem(key); }
    catch { return null; }
  });
  const change = (next: boolean) => {
    const value = next ? "1" : "0";
    setSaved(value);
    try { localStorage.setItem(key, value); }
    catch { /* 本地存储不可用时仍支持本次会话内折叠。 */ }
  };
  return { folded: saved === "1", change };
}

function SectionChevron({ folded }: { folded: boolean }) {
  return (
    <span aria-hidden="true" className={cn(
      "opacity-0 transition-[opacity,transform] duration-150 group-hover/section:opacity-100 group-focus-visible/section:opacity-100 group-has-[:focus-visible]/section:opacity-100 motion-reduce:transition-none [@media(hover:none)]:opacity-100",
      folded && "-rotate-90",
    )}>
      <ChevronDown size={12} />
    </span>
  );
}

export function SidebarMenuSection({ title, icon, open, count, onOpen }: {
  title: string;
  icon: ReactNode;
  open: boolean;
  count: number;
  onOpen: () => void;
}) {
  return (
    <button type="button" onClick={onOpen} aria-current={open ? "page" : undefined}
      className={cn(
        "mx-2 mb-0.5 flex h-8 shrink-0 cursor-pointer items-center gap-2 rounded-[8px] px-2 text-left text-[12.5px] text-fg-muted transition-colors hover:bg-fg/[0.055] hover:text-fg focus-visible:outline-2 focus-visible:outline-accent",
        open && "bg-fg/[0.08] font-medium text-fg",
      )}>
      <span aria-hidden="true" className="grid size-4 shrink-0 place-items-center text-fg-subtle">{icon}</span>
      <span className="min-w-0 flex-1 truncate">{title}</span>
      <span className="min-w-4 text-right text-11 tabular-nums text-fg-subtle">{count}</span>
    </button>
  );
}

export function TaskSectionHeading({ section, fold }: {
  section: SidebarSection;
  fold: ReturnType<typeof useSectionFold>;
}) {
  const { t } = useTranslation();
  const pinned = section === "pinned";
  return (
    <li className="mt-3 first:mt-1.5">
      <h2>
        <button
          type="button"
          data-testid={pinned ? "task-pinned-header" : "task-group-toggle"}
          aria-expanded={!fold.folded}
          onClick={() => fold.change(!fold.folded)}
          className="group/section flex h-7 w-full cursor-pointer items-center gap-1.5 rounded-md px-2 text-left text-11 font-medium text-fg-subtle transition-colors hover:text-fg focus-visible:text-fg focus-visible:outline-2 focus-visible:outline-accent"
        >
          <span>{pinned ? t("置顶") : t("任务")}</span>
          <SectionChevron folded={fold.folded} />
        </button>
      </h2>
    </li>
  );
}

export function ServerFolderRow({ database, engine, label, expanded, onToggle, reconnecting, onNew, busy }: {
  database?: boolean;
  engine?: DbEngine;
  label: string;
  expanded: boolean;
  onToggle: () => void;
  reconnecting: boolean;
  onNew?: () => void;
  busy: boolean;
}) {
  const { t } = useTranslation();
  const FolderIcon = database ? Database : expanded ? FolderOpen : Folder;
  const newLabel = database ? t("在此数据库新建任务") : t("在此服务器新建任务");
  return (
    <li className="group/srv relative mt-1">
      <button
        type="button"
        aria-expanded={expanded}
        onClick={onToggle}
        data-db-engine={engine}
        title={engine ? engineLabel(engine) + " · " + label : undefined}
        className={cn(
          "group/folder flex h-7 w-full cursor-pointer items-center gap-1.5 rounded-[7px] px-2 text-left text-12 text-fg-muted transition-colors hover:bg-fg/[0.05] hover:text-fg focus-visible:outline-2 focus-visible:outline-accent",
          onNew && "pr-7",
        )}
      >
        <span aria-hidden="true" className="relative grid size-4 shrink-0 place-items-center">
          <span className="inline-flex transition-opacity group-hover/srv:opacity-0 group-focus-visible/folder:opacity-0 motion-reduce:transition-none">
            {database && engine ? <DbEngineIcon engine={engine} connected size={16}/> : <FolderIcon size={15}/>}
          </span>
          <span className={cn(
            "absolute opacity-0 transition-[opacity,transform] duration-150 group-hover/srv:opacity-100 group-focus-visible/folder:opacity-100 motion-reduce:transition-none",
            !expanded && "-rotate-90",
          )}>
            <ChevronDown size={14} />
          </span>
        </span>
        <span className="min-w-0 flex-1 truncate">{label}</span>
        {reconnecting && (
          <span data-server-status="reconnecting" className="flex shrink-0 items-center gap-1 whitespace-nowrap text-10 text-accent">
            <span aria-hidden="true" className="size-2.5 animate-spin rounded-full border border-accent/35 border-t-accent motion-reduce:animate-none" />
            {t("重连中")}
          </span>
        )}
      </button>
      {onNew && (
        <Tooltip label={newLabel}>
          <button
            type="button"
            disabled={busy}
            aria-label={newLabel}
            onClick={onNew}
            className="pointer-events-none absolute right-1 top-1/2 grid size-5 -translate-y-1/2 place-items-center rounded text-fg-subtle opacity-0 transition hover:bg-fg/10 hover:text-fg focus-visible:pointer-events-auto focus-visible:opacity-100 group-hover/srv:pointer-events-auto group-hover/srv:opacity-100 disabled:opacity-30"
          >
            <Plus size={12} />
          </button>
        </Tooltip>
      )}
    </li>
  );
}
