import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type MouseEvent as ReactMouseEvent,
} from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import * as tauriCore from "@tauri-apps/api/core";
import { cancelDesktopMenu, openDesktopMenu } from "@/desktop-menu/bridge";
import { MenuItemRow, MenuSeparator, MenuSurface } from "@/components/ui/menu-surface";
import { OVERLAY_Z, useOverlayLayer } from "@/components/ui/overlay";
import { pushToast } from "@/components/ui/toast";
import { isMacOS } from "@/lib/platform";

/**
 * Reusable desktop context menu.
 *
 * Desktop conventions implemented here:
 * - right-click opens, and a right-click elsewhere moves the menu instead of
 *   closing and reopening it (no flicker);
 * - any left click outside, Escape, window blur, resize or scroll closes it;
 * - arrow keys / Home / End / Enter navigate and activate;
 * - items may carry `children`, which opens a submenu (hover, click, or →);
 * - the menu never overflows the viewport and never jumps after paint.
 *
 * It is `memo`ised and every listener is registered exactly once per open, so
 * a busy parent (a file list with hundreds of rows) re-rendering never touches
 * the menu.
 */

export interface ContextMenuItem {
  id?: string;
  label?: string;
  /**
   * Mostly a lucide icon; may be any component accepting
   * `{ size?, className? }` (e.g. the multi-colour VscodeLogoIcon).
   */
  icon?: React.ElementType;
  danger?: boolean;
  disabled?: boolean;
  separator?: boolean;
  /** Right-aligned secondary text (shortcut hint). */
  hint?: string;
  /**
   * 禁用原因（与主窗口按钮/横幅读同一句）。
   *
   * 菜单里没有空间铺长文案，所以它作为行的原生 tooltip 出现；`hint` 只留给
   * 快捷键。两者混用会让"Ctrl+W"和"固定项不参与预览替换"挤在同一列。
   */
  reason?: string;
  onSelect?: () => void;
  /**
   * Turns the item into a submenu parent. Selecting it (or hovering it, or →)
   * opens the child list; the parent's own `onSelect` is never fired.
   * Nesting is intentionally one level deep.
   */
  children?: ContextMenuItem[];
}

export interface ContextMenuState {
  x: number;
  y: number;
  items: ContextMenuItem[];
}

/** Distance kept from the viewport edge when clamping. */
const GAP = 4;
const DEFAULT_MIN_WIDTH = 184;
const NO_ITEMS: ContextMenuItem[] = [];

/**
 * Desktop-menu capability probe. Partial mocks of `@tauri-apps/api/core`
 * (tests, browser previews) do not expose `isTauri`; that must fall back to the
 * in-page menu instead of throwing inside the contextmenu handler.
 */
function isTauri(): boolean {
  try {
    const probe = (tauriCore as { isTauri?: () => boolean }).isTauri;
    return typeof probe === "function" ? probe() : false;
  } catch {
    // Vitest module mocks throw on missing exports; treat that as "browser".
    return false;
  }
}

/**
 * Global slot for "the context menu that is open right now". Every menu
 * registers its own close handler here while open; any other `useContextMenu`
 * closes it before opening its own.
 *
 * Without this, call sites that mount *several* independent menus — e.g. every
 * server row plus the blank-space list menu — would each keep their own open
 * state, and right-clicking a second area while the first menu is up leaves
 * both visible at once.
 */
let activeMenuClose: (() => void) | null = null;

/** Closes whichever context menu is open (no-op when none is). */
export function closeActiveContextMenu(): void {
  cancelDesktopMenu();
  activeMenuClose?.();
}

interface ContextMenuProps {
  open: boolean;
  x: number;
  y: number;
  items: ContextMenuItem[];
  onClose: () => void;
  /** Optional heading, e.g. the file the actions apply to. */
  title?: string;
  minWidth?: number;
}

export const ContextMenu = memo(function ContextMenu({
  open,
  x,
  y,
  items,
  onClose,
  title,
  minWidth = DEFAULT_MIN_WIDTH,
}: ContextMenuProps) {
  const ref = useRef<HTMLDivElement>(null);
  /** 浮层身份：菜单开着时，Esc 属于菜单而不是它下面的弹窗。 */
  useOverlayLayer(open, "menu");
  const { t } = useTranslation();
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  const [active, setActive] = useState(-1);
  /** Index of the parent item whose submenu is open, or `null`. */
  const [submenu, setSubmenu] = useState<number | null>(null);
  const [subActive, setSubActive] = useState(-1);
  const [subPos, setSubPos] = useState<{ x: number; y: number } | null>(null);

  // Per-item DOM nodes, needed to anchor the submenu next to its parent row.
  const itemRefs = useRef(new Map<number, HTMLElement>());
  const submenuRef = useRef<HTMLDivElement>(null);

  // Listeners are registered once per open, so they read through refs —
  // otherwise every parent re-render would tear down and re-add them.
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  const itemsRef = useRef(items);
  itemsRef.current = items;
  const activeRef = useRef(active);
  activeRef.current = active;
  const submenuRefValue = useRef(submenu);
  submenuRefValue.current = submenu;
  const subActiveRef = useRef(subActive);
  subActiveRef.current = subActive;

  const openSubmenu = useCallback((index: number) => {
    setSubmenu(index);
    setSubActive(-1);
  }, []);

  const resetSubmenu = useCallback(() => {
    setSubmenu(null);
    setSubActive(-1);
  }, []);

  // A new position (or a fresh open) means a new menu: drop the highlight.
  useEffect(() => {
    setActive(-1);
    resetSubmenu();
  }, [open, x, y, resetSubmenu]);

  // Claim the global singleton slot while open; another menu opening anywhere
  // (same or different useContextMenu) closes this one first.
  useEffect(() => {
    if (!open) return;
    const release = () => closeRef.current();
    activeMenuClose = release;
    return () => {
      if (activeMenuClose === release) activeMenuClose = null;
    };
  }, [open]);

  // Measure before paint. Until the measurement lands the menu is hidden, so
  // it never renders at the raw cursor position and then jumps.
  useLayoutEffect(() => {
    if (!open) {
      setPos(null);
      return;
    }
    const el = ref.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const fitsRight = x + rect.width + GAP <= window.innerWidth;
    const fitsLeft = x - rect.width >= GAP;
    const fitsBottom = y + rect.height + GAP <= window.innerHeight;
    const fitsTop = y - rect.height >= GAP;
    setPos({
      x: fitsRight
        ? Math.max(GAP, x)
        : fitsLeft
          ? x - rect.width
          : Math.max(GAP, window.innerWidth - rect.width - GAP),
      y: fitsBottom
        ? Math.max(GAP, y)
        : fitsTop
          ? y - rect.height
          : Math.max(GAP, window.innerHeight - rect.height - GAP),
    });
  }, [open, x, y, items]);

  // The submenu is anchored to its parent row, measured before paint like the
  // root menu, and flipped to the other side when it would leave the viewport.
  useLayoutEffect(() => {
    if (submenu === null) {
      setSubPos(null);
      return;
    }
    const anchor = itemRefs.current.get(submenu);
    if (!anchor) return;
    const anchorRect = anchor.getBoundingClientRect();
    const panel = submenuRef.current;
    const width = panel?.offsetWidth ?? DEFAULT_MIN_WIDTH;
    const height = panel?.offsetHeight ?? 0;

    // Prefer opening to the right of the row; flip left when it overflows.
    let left = anchorRect.right - 6;
    if (left + width > window.innerWidth - GAP) {
      left = Math.max(GAP, anchorRect.left - width + 6);
    }
    let top = anchorRect.top - 6;
    if (top + height > window.innerHeight - GAP) {
      top = Math.max(GAP, window.innerHeight - height - GAP);
    }
    setSubPos({ x: left, y: top });
  }, [submenu, items, open]);

  useEffect(() => {
    if (!open) return;

    const isInside = (target: EventTarget | null) =>
      target instanceof Node && (ref.current?.contains(target) ?? false);

    const onPointerDown = (event: PointerEvent) => {
      // A right-click must NOT close: the `contextmenu` that follows decides
      // whether another menu replaces this one. Closing here first is what
      // makes re-opening elsewhere flicker.
      if (event.button === 2 || (isMacOS() && event.button === 0 && event.ctrlKey)) return;
      if (isInside(event.target)) return;
      closeRef.current();
    };

    const onContextMenu = (event: MouseEvent) => {
      // Bubble phase: React handlers have already run. If one of them opened
      // a menu it called `preventDefault`, so leave this one alone and let the
      // incoming menu replace it in a single update.
      if (event.defaultPrevented) return;
      if (isInside(event.target)) {
        event.preventDefault();
        return;
      }
      closeRef.current();
    };

    const onKeyDown = (event: KeyboardEvent) => {
      // Escape unwinds one level: the submenu first, then the whole menu.
      if (event.key === "Escape") {
        event.preventDefault();
        if (submenuRefValue.current !== null) {
          setSubmenu(null);
          setSubActive(-1);
          return;
        }
        closeRef.current();
        return;
      }

      const current = itemsRef.current;
      const parent = submenuRefValue.current;
      const inSubmenu = parent !== null;
      const list = inSubmenu ? current[parent]?.children ?? [] : current;
      const selectable: number[] = [];
      list.forEach((item, index) => {
        if (!item.separator && !item.disabled) selectable.push(index);
      });
      const setIndex = (index: number) => (inSubmenu ? setSubActive(index) : setActive(index));

      if (event.key === "ArrowRight") {
        // Opens (or walks into) a submenu from the highlighted parent row.
        if (inSubmenu) return;
        const item = current[activeRef.current];
        if (item?.children?.length) {
          event.preventDefault();
          openSubmenu(activeRef.current);
        }
        return;
      }

      if (event.key === "ArrowLeft") {
        if (!inSubmenu) return;
        event.preventDefault();
        setSubmenu(null);
        setSubActive(-1);
        return;
      }

      if (event.key === "Enter") {
        event.preventDefault();
        const index = inSubmenu ? subActiveRef.current : activeRef.current;
        const item = list[index];
        if (!item || item.disabled || item.separator) return;
        if (item.children?.length) {
          if (!inSubmenu) openSubmenu(index);
          return;
        }
        closeRef.current();
        item.onSelect?.();
        return;
      }

      if (selectable.length === 0) return;

      if (event.key === "Home" || event.key === "End") {
        event.preventDefault();
        setIndex(event.key === "Home" ? selectable[0] : selectable[selectable.length - 1]);
        return;
      }

      if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      const at = selectable.indexOf(inSubmenu ? subActiveRef.current : activeRef.current);
      if (at < 0) {
        // Nothing focused yet: Down lands on the first item, Up on the last.
        setIndex(step === 1 ? selectable[0] : selectable[selectable.length - 1]);
        return;
      }
      setIndex(selectable[(at + step + selectable.length) % selectable.length]);
    };

    const onBlur = () => closeRef.current();
    // The menu is anchored to the cursor, not to an element, so a resize is
    // the only geometry change that can leave it pointing somewhere else.
    const onResize = () => closeRef.current();

    window.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("contextmenu", onContextMenu);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("blur", onBlur);
    window.addEventListener("resize", onResize);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("contextmenu", onContextMenu);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("resize", onResize);
    };
  }, [open, openSubmenu]);

  if (!open) return null;

  const submenuItems = submenu === null ? null : items[submenu]?.children;

  /**
   * 只有菜单里**真的有图标**时才留图标列。
   * 否则整列 14px 空格没有任何含义，只会让文字偏右、左边空一大块。
   */
  const showIconColumn = items.some((item) => !item.separator && Boolean(item.icon));
  const showSubIconColumn = (submenuItems ?? []).some(
    (item) => !item.separator && Boolean(item.icon),
  );

  return createPortal(
    <div
      ref={ref}
      role="menu"
      aria-label={title ?? t("Context menu")}
      className="fixed"
      style={{
        left: pos?.x ?? x,
        top: pos?.y ?? y,
        minWidth,
        zIndex: OVERLAY_Z.menu,
        visibility: pos ? "visible" : "hidden",
      }}
      onContextMenu={(event) => event.preventDefault()}
      onPointerLeave={() => {
        if (submenuRefValue.current === null) setActive(-1);
      }}
    >
      <MenuSurface flat={isMacOS()}>
        {title && (
          <div
            className="truncate px-2 pb-1 pt-0.5 text-10 font-semibold tracking-[0.06em] text-fg-subtle uppercase"
            title={title}
          >
            {title}
          </div>
        )}
        {items.map((item, index) => {
          if (item.separator) {
            return <MenuSeparator key={item.id ?? `sep-${index}`} />;
          }
          const hasChildren = (item.children?.length ?? 0) > 0;
          return (
            <MenuItemRow
              key={item.id ?? item.label ?? index}
              item={item}
              highlighted={active === index}
              hasChildren={hasChildren}
              submenuOpen={submenu === index}
              showIconColumn={showIconColumn}
              buttonRef={(node) => {
                if (node) itemRefs.current.set(index, node);
                else itemRefs.current.delete(index);
              }}
              onPointerEnter={() => {
                if (item.disabled) return;
                setActive(index);
                // Hovering a parent opens its submenu; hovering a leaf closes any
                // open one so the panel never belongs to a row the cursor left.
                if (hasChildren) openSubmenu(index);
                else resetSubmenu();
              }}
              onClick={() => {
                if (item.disabled) return;
                if (hasChildren) {
                  setSubmenu((current) => (current === index ? null : index));
                  setSubActive(-1);
                  return;
                }
                closeRef.current();
                item.onSelect?.();
              }}
            />
          );
        })}
      </MenuSurface>

      {submenuItems && (
        <div
          ref={submenuRef}
          role="menu"
          aria-label={items[submenu!]?.label ?? t("Submenu")}
          className="fixed"
          style={{
            left: subPos?.x ?? 0,
            top: subPos?.y ?? 0,
            zIndex: OVERLAY_Z.submenu,
            minWidth,
            visibility: subPos ? "visible" : "hidden",
          }}
          onContextMenu={(event) => event.preventDefault()}
          onPointerLeave={() => setSubActive(-1)}
        >
          <MenuSurface flat={isMacOS()}>
            {submenuItems.map((item, index) => {
              if (item.separator) {
                return <MenuSeparator key={item.id ?? `sub-sep-${index}`} />;
              }
              return (
                <MenuItemRow
                  key={item.id ?? item.label ?? index}
                  item={item}
                  highlighted={subActive === index}
                  showIconColumn={showSubIconColumn}
                  onPointerEnter={() => !item.disabled && setSubActive(index)}
                  onClick={() => {
                    if (item.disabled) return;
                    closeRef.current();
                    item.onSelect?.();
                  }}
                />
              );
            })}
          </MenuSurface>
        </div>
      )}
    </div>,
    document.body,
  );
});

/**
 * State helper for one menu. `onContextMenu` builds the items at click time,
 * so nothing is allocated while the menu is closed.
 *
 * ```tsx
 * const menu = useContextMenu();
 * <div onContextMenu={menu.onContextMenu(() => [ … ])} />
 * <ContextMenu {...menu.props} />
 * ```
 */
export function useContextMenu() {
  const [state, setState] = useState<ContextMenuState | null>(null);
  const { t } = useTranslation();

  const close = useCallback(() => setState(null), []);

  const onContextMenu = useCallback(
    (build: (event: ReactMouseEvent) => ContextMenuItem[]) =>
      (event: ReactMouseEvent) => {
        event.preventDefault();
        event.stopPropagation();
        // 只收旧 DOM 菜单。桌面菜单交给 bridge 替换，不能先 cancel 再 show。
        activeMenuClose?.();
        let items: ContextMenuItem[];
        try {
          items = build(event);
        } catch (error) {
          // 业务侧构造菜单时抛错（例如读到了还没加载的 store）以前是**静默**
          // 的：右键点了没反应，控制台之外没有任何线索。至少把原因说出来。
          console.error("[context-menu] builder failed", error);
          pushToast(
            `${t("右键菜单构建失败")}：${error instanceof Error ? error.message : String(error)}`,
            "error",
          );
          return;
        }
        if (isTauri()) {
          // 桌面窗口才能画出主窗口边界；**任何失败都要退回页面内菜单**，
          // 包括"窗口没能在超时内显示"这种既不抛错也不出画面情况。
          const fallback = () => setState({ x: event.clientX, y: event.clientY, items });
          void openDesktopMenu(items, { x: event.clientX, y: event.clientY }, {
            onUnavailable: fallback,
          }).catch((error) => {
            console.error("[context-menu] desktop menu failed", error);
            fallback();
          });
          return;
        }
        setState({ x: event.clientX, y: event.clientY, items });
      },
    [t],
  );

  /**
   * 命令式打开菜单（用于工具栏「⋯」这类点击触发、而不是右键的入口）。
   * 坐标是来源窗口客户区里的 CSS 像素；屏幕定位由桌面菜单窗口负责。
   */
  const openAt = useCallback((x: number, y: number, items: ContextMenuItem[]) => {
    activeMenuClose?.();
    const fallback = () => setState({ x, y, items });
    if (isTauri()) {
      void openDesktopMenu(items, { x, y }, { onUnavailable: fallback }).catch((error) => {
        console.error("[context-menu] desktop menu failed", error);
        fallback();
      });
      return;
    }
    fallback();
  }, []);

  return {
    /** Spread onto <ContextMenu>. */
    props: {
      open: state !== null,
      x: state?.x ?? 0,
      y: state?.y ?? 0,
      items: state?.items ?? NO_ITEMS,
      onClose: close,
    },
    onContextMenu,
    openAt,
    close,
  };
}

/** Alias kept for call sites that only need the menu props. */
export const EMPTY_CONTEXT_MENU_ITEMS = NO_ITEMS;
