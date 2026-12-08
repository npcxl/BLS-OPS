import { useCallback, useEffect, useState, type CSSProperties } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useTranslation } from "react-i18next";
import {
  History,
  Languages,
  Monitor,
  Moon,
  PanelLeftOpen,
  PanelRight,
  Pin,
  PinOff,
  Search,
  Sun,
} from "@/components/icons";
import { Select } from "@/components/ui/select";
import { useIsDarkTheme, useThemeMode, type ThemeMode } from "@/hooks/use-theme";
import type { LocaleCode } from "@/i18n";
import { useLocale } from "@/i18n/use-locale";
import { cn } from "@/lib/cn";
import { isMacOS } from "@/lib/platform";
import { useExtremeStore } from "@/stores/extreme-store";
import { useWorkbenchStore } from "@/stores/workbench-store";
import {
  BrandLogoMark,
  useExtremeColorCycle,
  usePrefersReducedMotion,
} from "./brand-logo";
import { connectedSessionFor } from "./views/terminal/extreme-core/enter-extreme";
import { ToolbarIcon } from "./views/terminal/ToolbarIcon";
import { hasContextSidebar } from "./module-server-sidebar";
import { WindowControls } from "./window-controls";

/** 普通模式各模块的标题 i18n key，渲染处统一走 `t(...)`。 */
const MODULE_TITLES: Record<string, string> = {
  ssh: "Module: Terminal",
  servers: "Module: Servers",
  services: "Module: Services",
  logs: "Module: Logs",
  projects: "Module: Projects",
  commands: "Module: Commands",
  deploy: "Module: Deploy",
  tasks: "Module: Tasks",
  ai: "Module: AI",
  settings: "Module: Settings",
};

type AppMode = "extreme" | "normal";

/**
 * 安全地拿当前窗口句柄。
 *
 * 浏览器预览与 jsdom 里没有 Tauri 运行时，`getCurrentWindow()` 会抛错；
 * 拿不到就当"没有窗口"，不能让整条标题栏崩溃。
 */
function currentWindow(): ReturnType<typeof getCurrentWindow> | null {
  try {
    return getCurrentWindow();
  } catch {
    return null;
  }
}

/** 窗口置顶开关：初值从真实窗口状态读取。 */
function useAlwaysOnTop(): [boolean, () => void] {
  const [onTop, setOnTop] = useState(false);

  useEffect(() => {
    const win = currentWindow();
    if (!win || typeof win.isAlwaysOnTop !== "function") return undefined;
    let alive = true;
    void win
      .isAlwaysOnTop()
      .then((value) => {
        if (alive && typeof value === "boolean") setOnTop(value);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  const toggle = useCallback(() => {
    setOnTop((current) => {
      const next = !current;
      const win = currentWindow();
      if (win && typeof win.setAlwaysOnTop === "function") {
        void win.setAlwaysOnTop(next).catch(() => {});
      }
      return next;
    });
  }, []);

  return [onTop, toggle];
}

/**
 * macOS 原生全屏检测：全屏时系统红绿灯会自动移入顶部隐藏菜单栏，
 * 顶栏左侧不再保留 78px 红绿灯留白；Windows 端始终返回 false 且不挂监听。
 */
function useIsMacFullscreen(enabled: boolean): boolean {
  const [fullscreen, setFullscreen] = useState(false);

  useEffect(() => {
    if (!enabled) {
      setFullscreen(false);
      return undefined;
    }
    const win = currentWindow();
    if (!win || typeof win.isFullscreen !== "function") return undefined;
    let alive = true;
    let unlisten: (() => void) | undefined;

    const sync = () => {
      void win
        .isFullscreen()
        .then((value) => {
          if (alive && typeof value === "boolean") {
            setFullscreen((prev) => (prev === value ? prev : value));
          }
        })
        .catch(() => {});
    };

    sync();
    if (typeof win.onResized === "function") {
      void win
        .onResized(sync)
        .then((off) => {
          if (alive) unlisten = off;
          else off();
        })
        .catch(() => {});
    }

    return () => {
      alive = false;
      unlisten?.();
    };
  }, [enabled]);

  return fullscreen;
}

/**
 * 统一应用标题栏（主窗口唯一一套标题栏与窗口控制）。
 *
 * 视觉以原 ExtremeHeader 为基准：
 * - 左侧：Windows 放 32×32 模式 Logo 容器 + 模式下拉（「超能模式 ⌄」/「普通模式 ⌄」）；
 *   macOS 左侧预留红绿灯位，Logo 移至左下导航栏，顶栏紧接模式下拉更清爽；
 *   + 普通模式侧栏恢复入口（仅收起时） + 当前上下文信息；
 * - 右侧：全局搜索 + 主题 + 语言 + 置顶 + 超能上下文按钮（远程工作区 / 任务历史）
 *   + Windows 原生风格窗口控制（macOS 右侧不重复画）。
 */
export function AppTopBar() {
  const { t } = useTranslation();
  const mac = isMacOS();
  const macFullscreen = useIsMacFullscreen(mac);
  const isDark = useIsDarkTheme();
  const prefersReducedMotion = usePrefersReducedMotion();

  const extremeActive = useExtremeStore((s) => s.active);
  const extremeColorCycle = useExtremeColorCycle(extremeActive && !prefersReducedMotion, isDark);
  const extremeServer = useExtremeStore((s) => s.server);
  const extremeServerHost = useExtremeStore((s) => s.serverHost);
  const extremeWorkspaceId = useExtremeStore((s) => s.workspaceId);
  const extremePaneView = useExtremeStore((s) => s.paneView);
  const extremeRailCollapsed = useExtremeStore((s) => s.railCollapsed);
  const setHistoryOpen = useExtremeStore((s) => s.setHistoryOpen);
  const requestPaneToggle = useExtremeStore((s) => s.requestPaneToggle);

  const activeModule = useWorkbenchStore((s) => s.activeModule);
  const sidebarCollapsed = useWorkbenchStore((s) => s.sidebarCollapsed);
  const setSidebarCollapsed = useWorkbenchStore((s) => s.setSidebarCollapsed);
  const setCommandPaletteOpen = useWorkbenchStore((s) => s.setCommandPaletteOpen);

  const [themeMode, setThemeMode] = useThemeMode();
  const { locale, locales, setLocale } = useLocale();
  const [onTop, toggleOnTop] = useAlwaysOnTop();

  const mode: AppMode = extremeActive ? "extreme" : "normal";
  const canExpandSidebar = !extremeActive && sidebarCollapsed && hasContextSidebar(activeModule);
  const extremePaneShown = extremePaneView !== "hidden" && Boolean(extremeWorkspaceId);

  const handleModeChange = (next: string) => {
    if (next === mode) return;
    if (next === "extreme") {
      useExtremeStore.getState().openExtremeMode(connectedSessionFor);
    } else if (next === "normal") {
      // 必须走 exit() 保留超能现场，绝不调用 close() 清掉当前对话。
      useExtremeStore.getState().exit();
    }
  };

  const modeOptions = [
    { value: "extreme", label: t("超能模式") },
    { value: "normal", label: t("普通模式") },
  ];

  const themeOptions = [
    {
      value: "system",
      label: t("Follow system"),
      icon: <Monitor size={13} strokeWidth={1.75} />,
    },
    { value: "light", label: t("Light"), icon: <Sun size={13} strokeWidth={1.75} /> },
    { value: "dark", label: t("Dark"), icon: <Moon size={13} strokeWidth={1.75} /> },
  ];

  return (
    <header
      data-tauri-drag-region
      data-platform={mac ? "mac" : "win"}
      data-mac-fullscreen={mac && macFullscreen ? "true" : undefined}
      className={cn(
        "group page-toolbar extreme-core-header extreme-core-frosted relative z-30 flex shrink-0 select-none items-center gap-1.5 border-b-0",
        mac
          ? cn("min-h-[40px] pr-2.5", macFullscreen ? "pl-2.5" : "pl-[78px]")
          : "pl-2 pr-0",
      )}
    >
      {/* 左侧核心区：固定尺寸 Logo 容器 + 优先保留的模式下拉菜单；超能模式展开左栏时宽度与左栏对齐，使右侧上下文信息与对话卡片左缘齐平 */}
      <div
        className="extreme-topbar-leading flex shrink-0 items-center gap-1"
        data-align-chat={extremeActive && !extremeRailCollapsed ? "true" : undefined}
        data-platform={mac ? "mac" : "win"}
        data-mac-fullscreen={mac && macFullscreen ? "true" : undefined}
        data-tauri-drag-region
      >
        {!mac && (
          <div className="grid h-8 w-8 shrink-0 place-items-center" data-tauri-drag-region>
            <BrandLogoMark
              animated={extremeActive && !prefersReducedMotion}
              color={extremeColorCycle.logoColor}
              isDark={isDark}
            />
          </div>
        )}

        <div data-tauri-drag-region="false" className="shrink-0">
          <Select
            variant="menu"
            className="shrink-0"
            value={mode}
            ariaLabel={t("切换模式")}
            testId="app-mode-select"
            menuMinWidth={148}
            options={modeOptions}
            renderValue={
              extremeActive
                ? (selected) => (
                    <span
                      data-testid="extreme-mode-label"
                      data-grad-from={extremeColorCycle.textFrom}
                      data-grad-to={extremeColorCycle.textTo}
                      data-logo-color={extremeColorCycle.logoColor}
                      data-next-logo-color={extremeColorCycle.nextLogoColor}
                      className="extreme-mode-label-gradient min-w-0 truncate"
                      style={
                        {
                          "--extreme-grad-from": extremeColorCycle.textFrom,
                          "--extreme-grad-to": extremeColorCycle.textTo,
                        } as CSSProperties
                      }
                    >
                      {selected.label}
                    </span>
                  )
                : undefined
            }
            onChange={handleModeChange}
          />
        </div>

        {extremeActive && extremeRailCollapsed && (
          <button
            type="button"
            aria-label={t("展开会话列表")}
            title={t("展开会话列表")}
            data-tauri-drag-region="false"
            onClick={() => useExtremeStore.getState().setRailCollapsed(false)}
            className="flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-[8px] text-fg-muted transition-colors hover:bg-fg/8 hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
          >
            <PanelRight size={15} />
          </button>
        )}

        {canExpandSidebar && (
          <button
            type="button"
            aria-label={t("Expand sidebar")}
            title={t("Expand sidebar")}
            data-tauri-drag-region="false"
            onClick={() => setSidebarCollapsed(false)}
            className="flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-[8px] text-fg-muted transition-colors hover:bg-fg/8 hover:text-fg focus-visible:outline-2 focus-visible:outline-accent"
          >
            <PanelLeftOpen size={13} strokeWidth={1.8} />
          </button>
        )}
      </div>

      {/* 中间上下文信息：超能模式下左缘与下方对话工作区卡片对齐；普通模式下留空作为拖拽区，模块标题居中且仅悬停标题栏时显现 */}
      <div
        className="flex min-w-0 flex-1 items-center gap-2 overflow-hidden text-12"
        data-tauri-drag-region
      >
        {extremeActive && extremeServer ? (
          <>
            <span className="truncate text-13 font-semibold tracking-[-0.01em] text-fg" title={extremeServer}>
              {extremeServer}
            </span>
            {extremeServerHost && extremeServerHost !== extremeServer && (
              <span
                className="hidden min-w-0 truncate font-mono text-11 text-fg-subtle sm:inline"
                title={extremeServerHost}
              >
                {extremeServerHost}
              </span>
            )}
          </>
        ) : null}
      </div>

      {!extremeActive && (
        <span
          data-testid="normal-module-title"
          className="pointer-events-none absolute left-1/2 max-w-[40%] -translate-x-1/2 truncate text-11 font-medium text-fg-subtle opacity-0 transition-opacity duration-150 group-hover:opacity-100"
        >
          {t(MODULE_TITLES[activeModule] ?? "Ops Workbench")}
        </span>
      )}

      {/* 右侧统一工具按钮 + 超能上下文按钮 + 原生窗口控制 */}
      <div className="ml-auto flex shrink-0 items-center gap-1" data-tauri-drag-region="false">
        <ToolbarIcon
          label={t("Search actions, servers, tasks…")}
          icon={Search}
          onClick={() => setCommandPaletteOpen(true)}
        />
        <Select
          variant="menu"
          iconOnly
          className="shrink-0"
          value={themeMode}
          ariaLabel={t("Theme")}
          testId="extreme-theme-select"
          menuMinWidth={148}
          options={themeOptions}
          onChange={(next) => setThemeMode(next as ThemeMode)}
        />
        <Select
          variant="menu"
          iconOnly
          className="shrink-0"
          value={locale}
          ariaLabel={t("Language")}
          testId="extreme-locale-select"
          menuMinWidth={148}
          options={locales.map((item) => ({
            value: item.code,
            label: item.native,
            icon: <Languages size={13} strokeWidth={1.75} />,
          }))}
          onChange={(next) => setLocale(next as LocaleCode)}
        />
        <ToolbarIcon
          label={t("Always on top of other windows")}
          icon={onTop ? PinOff : Pin}
          active={onTop}
          activeTone="neutral"
          onClick={toggleOnTop}
        />
        {extremeActive && extremeWorkspaceId && (
          <ToolbarIcon
            label={extremePaneShown ? t("收起远程工作区") : t("远程工作区")}
            icon={PanelRight}
            active={extremePaneShown}
            activeTone="neutral"
            onClick={requestPaneToggle}
          />
        )}
        {extremeActive && (
          <ToolbarIcon
            label={t("任务历史")}
            icon={History}
            onClick={() => setHistoryOpen(true)}
          />
        )}
        {!mac && <WindowControls />}
      </div>
    </header>
  );
}
