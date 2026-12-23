import { choiceMenu } from "@/platform/macos/controls";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { Check, Stack3Icon, X } from "@/components/icons";
import { isTopOverlayLayer, OVERLAY_Z, useOverlayLayer } from "@/components/ui/overlay";
import type { PaneTab } from "@/components/ui/pane-tab-bar";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";

const PANEL_WIDTH = 248;
const PANEL_MAX_HEIGHT = 320;
const MIN_SPACE_BELOW = 180;

interface PanelPosition {
  left: number;
  width: number;
  maxHeight: number;
  top?: number;
  bottom?: number;
}

/**
 * 工作区顶栏的「已打开的标签」快捷切换入口。
 *
 * 右栏偏窄、横向标签页需要滚动时，点开浮窗即可一次看到当前会话所有已打开
 * 的标签，点击直接切换过去，也支持顺手关掉不需要的标签。
 */
export function WorkspaceOpenTabsButton({
  tabs,
  activeTab,
  onSelect,
}: {
  tabs: PaneTab[];
  activeTab: string;
  onSelect: (id: string) => void;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [cursor, setCursor] = useState(0);
  const [position, setPosition] = useState<PanelPosition | null>(null);
  const buttonRef = useRef<HTMLButtonElement | null>(null);
  const panelRef = useRef<HTMLDivElement | null>(null);
  const layer = useOverlayLayer(open, "workspace-open-tabs");

  const close = useCallback((returnFocus = false) => {
    setOpen(false);
    if (returnFocus) buttonRef.current?.focus();
  }, []);

  const toggle = () => {
    if (open) {
      close(false);
      return;
    }
    const activeIndex = tabs.findIndex((item) => item.id === activeTab);
    setCursor(activeIndex >= 0 ? activeIndex : 0);
    const closable = tabs.filter(item => item.onClose);
    if (choiceMenu(buttonRef.current, [
      ...tabs.map(item => ({ label: item.label, checked: item.id === activeTab,
        disabled: item.disabled, subtitle: item.title, select: () => choose(item.id) })),
      ...closable.map((item,i) => ({label: t("关闭标签") + " · " + item.label, symbol: "xmark",
        separatorBefore: i === 0, select: () => item.onClose?.()})),
    ], () => setOpen(true))) return;
    setOpen(true);
  };

  const choose = useCallback(
    (id: string) => {
      onSelect(id);
      close(false);
    },
    [close, onSelect],
  );

  // 列表缩短时把高亮游标夹回合法范围，避免键盘回车落空。
  useEffect(() => {
    if (!open) return;
    setCursor((current) => {
      if (tabs.length === 0) return 0;
      return Math.min(current, tabs.length - 1);
    });
  }, [open, tabs.length]);

  useLayoutEffect(() => {
    if (!open) return;
    const update = () => {
      const rect = buttonRef.current?.getBoundingClientRect();
      if (!rect) return;
      const viewportWidth = window.innerWidth || PANEL_WIDTH + 16;
      const viewportHeight = window.innerHeight || PANEL_MAX_HEIGHT + 64;
      const width = Math.min(PANEL_WIDTH, Math.max(180, viewportWidth - 16));
      const left = Math.max(8, Math.min(rect.right - width, viewportWidth - width - 8));
      const spaceBelow = viewportHeight - rect.bottom - 8;
      const spaceAbove = rect.top - 8;
      const dropUp = spaceBelow < MIN_SPACE_BELOW && spaceAbove > spaceBelow;
      setPosition({
        left,
        width,
        maxHeight: Math.max(140, Math.min(PANEL_MAX_HEIGHT, dropUp ? spaceAbove : spaceBelow)),
        ...(dropUp
          ? { bottom: viewportHeight - rect.top + 6 }
          : { top: rect.bottom + 6 }),
      });
    };
    update();
    window.addEventListener("resize", update);
    window.addEventListener("scroll", update, true);
    return () => {
      window.removeEventListener("resize", update);
      window.removeEventListener("scroll", update, true);
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (buttonRef.current?.contains(target) || panelRef.current?.contains(target)) return;
      close(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    return () => document.removeEventListener("pointerdown", onPointerDown);
  }, [open, close]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || !isTopOverlayLayer(layer.id)) return;
      event.preventDefault();
      close(true);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, layer.id, close]);

  useEffect(() => {
    if (open && position) panelRef.current?.focus();
  }, [open, position]);

  const onMenuKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (tabs.length === 0) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const delta = event.key === "ArrowDown" ? 1 : -1;
      setCursor((current) => (current + delta + tabs.length) % tabs.length);
      return;
    }
    if (event.key === "Home") {
      event.preventDefault();
      setCursor(0);
      return;
    }
    if (event.key === "End") {
      event.preventDefault();
      setCursor(tabs.length - 1);
      return;
    }
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      const target = tabs[cursor];
      if (target && !target.disabled) choose(target.id);
    }
  };

  return (
    <>
      <Tooltip label={t("已打开的标签")}>
        <button
          ref={buttonRef}
          type="button"
          aria-label={t("已打开的标签")}
          aria-haspopup="menu"
          aria-expanded={open}
          data-tauri-drag-region="false"
          onClick={toggle}
          className={cn(
            "flex h-7 w-7 cursor-pointer items-center justify-center rounded-[8px] text-fg-muted transition-colors duration-150 ease-out hover:bg-fg/8 hover:text-fg",
            open && "bg-fg/10 text-fg",
          )}
        >
          <Stack3Icon size={13} strokeWidth={1.75} />
        </button>
      </Tooltip>

      {open &&
        position &&
        createPortal(
          <div
            ref={panelRef}
            role="menu"
            tabIndex={-1}
            aria-label={t("已打开的标签")}
            onKeyDown={onMenuKeyDown}
            className="page-overlay-surface overlay-enter fixed flex flex-col overflow-hidden rounded-xl border border-line/70 outline-none"
            style={{
              left: position.left,
              width: position.width,
              maxHeight: position.maxHeight,
              top: position.top,
              bottom: position.bottom,
              zIndex: OVERLAY_Z.popover + Math.min(layer.depth, 8) * 2,
            }}
          >
            <div className="flex shrink-0 items-center justify-between gap-2 border-b border-line/60 px-2.5 py-1.5">
              <span className="text-11 font-medium text-fg-muted">{t("已打开的标签")}</span>
              <span className="text-10 text-fg-subtle">
                {t("共 {{count}} 个标签", { count: tabs.length })}
              </span>
            </div>

            <div className="min-h-0 flex-1 overflow-y-auto p-1">
              {tabs.length === 0 ? (
                <p className="px-2 py-4 text-center text-11 text-fg-subtle">
                  {t("暂无已打开的标签")}
                </p>
              ) : (
                tabs.map((item, index) => {
                  const Icon = item.icon;
                  const isActive = item.id === activeTab;
                  const isHighlighted = index === cursor;
                  return (
                    <div
                      key={item.id}
                      onMouseEnter={() => setCursor(index)}
                      className={cn(
                        "group flex items-center gap-1 rounded-lg px-1 transition-colors",
                        isActive
                          ? "bg-fg/8 text-fg"
                          : isHighlighted
                            ? "bg-surface-hover text-fg"
                            : "text-fg-muted hover:bg-surface-hover hover:text-fg",
                      )}
                    >
                      <button
                        type="button"
                        role="menuitemradio"
                        aria-checked={isActive}
                        disabled={item.disabled}
                        data-open-tab-id={item.id}
                        onClick={() => {
                          if (!item.disabled) choose(item.id);
                        }}
                        className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 py-1.5 pl-1.5 pr-1 text-left text-12 disabled:cursor-not-allowed disabled:opacity-45"
                        title={item.title ?? item.label}
                      >
                        {Icon && (
                          <Icon
                            size={13}
                            strokeWidth={1.75}
                            className={cn(
                              "shrink-0",
                              isActive ? "text-accent" : "text-fg-subtle",
                            )}
                          />
                        )}
                        <span
                          className={cn(
                            "min-w-0 flex-1 truncate",
                            isActive && "font-medium text-fg",
                          )}
                        >
                          {item.label}
                        </span>
                        {item.badge !== undefined && item.badge !== null && (
                          <span className="shrink-0">{item.badge}</span>
                        )}
                        {isActive && (
                          <Check size={12} strokeWidth={2} className="shrink-0 text-accent" />
                        )}
                      </button>

                      {item.onClose && (
                        <button
                          type="button"
                          aria-label={t("关闭标签")}
                          title={t("关闭标签")}
                          onClick={(event) => {
                            event.stopPropagation();
                            item.onClose?.();
                          }}
                          className="flex size-5 shrink-0 cursor-pointer items-center justify-center rounded-md text-fg-subtle opacity-0 transition-opacity group-hover:opacity-80 hover:bg-fg/10 hover:text-fg hover:opacity-100 focus-visible:opacity-100"
                        >
                          <X size={11} />
                        </button>
                      )}
                    </div>
                  );
                })
              )}
            </div>
          </div>,
          document.body,
        )}
    </>
  );
}
