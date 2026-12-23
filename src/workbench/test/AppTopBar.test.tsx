import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import type { NavModule } from "@/workbench/types";

/**
 * The top bar owns the *only* way back once the rail is collapsed — the rail's
 * own 收起 button disappears with it. These guard both halves: the button must
 * appear when there is something to expand, and must stay away for modules
 * that never had a sidebar (设置 / 命令 / 部署 …), where it would be dead UI.
 */
const win = vi.hoisted(() => ({
  close: vi.fn(),
  minimize: vi.fn(),
  toggleMaximize: vi.fn(),
  isMaximized: vi.fn(async () => false),
  isFullscreen: vi.fn(async () => false),
  onResized: vi.fn(async () => () => {}),
  isAlwaysOnTop: vi.fn(async () => false),
  setAlwaysOnTop: vi.fn(async () => {}),
}));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));
vi.mock("@/components/reactbits/ElectricLogo", () => ({
  default: () => <div data-testid="mock-electric-logo" />,
}));

import { version } from "../../../package.json";
import { i18n } from "@/i18n";
import { useExtremeStore } from "@/stores/extreme-store";
import { useWorkbenchStore } from "@/stores/workbench-store";
import { AppTopBar } from "../AppTopBar";
import { NavigationRail } from "../NavigationRail";
import { ExtremeNavigationRail } from "../views/terminal/extreme-core/ExtremeNavigationRail";
import { CONTEXT_SIDEBAR_MODULES } from "../module-server-sidebar";

(globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let holder: HTMLDivElement;
let root: Root;
let originalUserAgent: string;

const expandButton = () =>
  document.body.querySelector<HTMLElement>('[aria-label="Expand sidebar"]');

const windowButton = (label: string) =>
  document.body.querySelector<HTMLElement>(`header [aria-label="${label}"]`);

/** The top bar branches on the host platform, so swap the UA in place. */
function setUserAgent(ua: string) {
  Object.defineProperty(navigator, "userAgent", { value: ua, configurable: true });
}

async function render(module: NavModule, collapsed: boolean) {
  useWorkbenchStore.setState({ activeModule: module, sidebarCollapsed: collapsed });
  await act(async () => {
    root.render(<AppTopBar />);
  });
}

beforeEach(() => {
  originalUserAgent = navigator.userAgent;
  setUserAgent(
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/128 Safari/537.36",
  );
  holder = document.createElement("div");
  document.body.appendChild(holder);
  root = createRoot(holder);
});

afterEach(async () => {
  vi.unstubAllEnvs();
  act(() => root.unmount());
  holder.remove();
  setUserAgent(originalUserAgent);
  useExtremeStore.setState({
    active: false,
    serverId: null,
    server: null,
    serverHost: null,
    sessionId: null,
    workspaceId: null,
    workspaces: [],
    messages: [],
    draft: "",
    paneView: "hidden",
    historyOpen: false,
    paneToggleRequest: 0,
  });
  await i18n.changeLanguage("en");
  win.close.mockClear();
  win.minimize.mockClear();
  win.toggleMaximize.mockClear();
});

describe("AppTopBar 开发版标识", () => {
  it.each([
    [true, "development", true],
    [false, "development", true],
    [false, "production", false],
  ] as const)("DEV=%s，构建模式 %s", async (dev, mode, visible) => {
    vi.stubEnv("DEV", dev);
    vi.stubEnv("MODE", mode);
    await render("ssh", false);
    const label = holder.querySelector('header [data-testid="dev-version"]');
    if (!visible) {
      expect(label).toBeNull();
      return;
    }
    expect(label?.textContent).toContain(`v${version}`);
    expect(label?.querySelector("span")?.textContent).toBe("dev");
    expect(label?.hasAttribute("data-tauri-drag-region")).toBe(true);
  });
});

describe("AppTopBar 侧边栏展开入口", () => {
  it("左上角常驻应用 Logo（public/logo.png，与 exe/网页图标同源）", async () => {
    await render("ssh", false);
    const logo = holder.querySelector<HTMLImageElement>('header img[src="/logo.png"]');
    expect(logo).not.toBeNull();
    expect(logo?.getAttribute("alt")).toBe("Ops Workbench");
    // 点击穿透到整条拖拽栏：点 Logo = 拖动窗口。
    expect(logo?.className).toContain("pointer-events-none");
  });

  it("keeps the Mac sidebar toggle below the logo and out of the header in both modes", async () => {
    setUserAgent("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_5)");
    useWorkbenchStore.setState({ activeModule: "ssh", sidebarCollapsed: true });
    useExtremeStore.setState({ railCollapsed: true });
    for (const work of [false, true]) {
      await act(async () => root.render(<>
        <AppTopBar />
        {work ? <ExtremeNavigationRail activePage="home" onOpenPage={() => {}} onItemMouseDown={() => {}} />
          : <NavigationRail />}
      </>));
      const button = holder.querySelector<HTMLButtonElement>('nav [data-testid="mac-rail-logo"] + div button')!;
      expect(holder.querySelector('header [aria-label="Expand sidebar"]')).toBeNull();
      expect(button.getAttribute("aria-expanded")).toBe("false");
      await act(async () => button.click());
      expect(button.getAttribute("aria-expanded")).toBe("true");
      await act(async () => button.click());
      expect(button.getAttribute("aria-expanded")).toBe("false");
    }
    useExtremeStore.setState({ railCollapsed: false });
  });

  it("shows the expand button when a collapsed module has a rail", async () => {
    await render("ssh", true);
    expect(expandButton()).not.toBeNull();
  });

  it("offers it for every rail module, not just the terminal", async () => {
    for (const module of CONTEXT_SIDEBAR_MODULES) {
      await render(module, true);
      expect(expandButton(), `${module} 应有展开按钮`).not.toBeNull();
    }
  });

  it("hides it for modules that have no sidebar at all", async () => {
    const railLess: NavModule[] = ["settings", "commands", "deploy", "tasks", "ai", "servers"];

    for (const module of railLess) {
      await render(module, true);
      // Collapsing is a no-op there, so there is nothing to expand back.
      expect(expandButton(), `${module} 不应显示展开按钮`).toBeNull();
    }
  });

  it("stays hidden while the rail is already open — it has its own 收起 button", async () => {
    await render("ssh", false);
    expect(expandButton()).toBeNull();
  });

  it("expands the rail when clicked", async () => {
    await render("ssh", true);
    await act(async () => {
      expandButton()!.click();
    });
    expect(useWorkbenchStore.getState().sidebarCollapsed).toBe(false);
  });

  it("keeps the button clickable rather than swallowed by the window drag region", async () => {
    await render("ssh", true);
    expect(expandButton()?.getAttribute("data-tauri-drag-region")).toBe("false");
  });

  it("keeps the collapse/expand state across module switches", async () => {
    await render("ssh", true);
    await render("settings", true);
    expect(expandButton()).toBeNull();

    // Back to a rail module: the state is global, so the way back is there.
    await render("ssh", true);
    expect(expandButton()).not.toBeNull();
  });
});

/**
 * macOS keeps the native decorations (see src-tauri/tauri.macos.conf.json), so
 * the traffic lights are real system controls and must never be duplicated by
 * our own buttons. Everywhere else the window is frameless and the bar owns the
 * caption buttons.
 */
describe("AppTopBar 窗口按钮", () => {
  it("renders the three caption buttons on Windows", async () => {
    await render("ssh", false);
    expect(windowButton("Minimize")).not.toBeNull();
    expect(windowButton("Maximize")).not.toBeNull();
    expect(windowButton("Close window")).not.toBeNull();
  });

  it("drives the window when they are clicked", async () => {
    await render("ssh", false);
    await act(async () => {
      windowButton("Minimize")!.click();
      windowButton("Maximize")!.click();
      windowButton("Close window")!.click();
    });
    expect(win.minimize).toHaveBeenCalledOnce();
    expect(win.toggleMaximize).toHaveBeenCalledOnce();
    expect(win.close).toHaveBeenCalledOnce();
  });

  it("keeps them clickable rather than swallowed by the window drag region", async () => {
    await render("ssh", false);
    for (const label of ["Minimize", "Maximize", "Close window"]) {
      expect(windowButton(label)?.getAttribute("data-tauri-drag-region")).toBe("false");
    }
  });

  it("draws none of them on macOS — the native traffic lights are there", async () => {
    setUserAgent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15");
    win.isFullscreen.mockResolvedValueOnce(false);
    await render("ssh", false);
    expect(windowButton("Minimize")).toBeNull();
    expect(windowButton("Maximize")).toBeNull();
    expect(windowButton("Close window")).toBeNull();
    const header = holder.querySelector("header")!;
    expect(header.dataset.platform).toBe("mac");
    expect(header.className).toContain("pl-[78px]");
    expect(header.className).toContain("min-h-[40px]");
  });

  it("drops the traffic-light left inset in macOS native fullscreen", async () => {
    setUserAgent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15");
    win.isFullscreen.mockResolvedValueOnce(true);
    await render("ssh", false);
    const header = holder.querySelector("header")!;
    expect(header.dataset.macFullscreen).toBe("true");
    expect(header.className).toContain("pl-2.5");
    expect(header.className).not.toContain("pl-[78px]");
  });
});

describe("AppTopBar 统一模式切换、Logo 与上下文入口", () => {
  const modeButton = () =>
    holder.querySelector<HTMLButtonElement>('[data-testid="app-mode-select"]');

  it("模式下拉只有 Work 与 OPS 两项，支持中英文切换、键盘导航、Esc 焦点回收与重复点选不重置", async () => {
    await i18n.changeLanguage("zh-CN");
    useExtremeStore.getState().openExtremeMode();
    await render("ssh", false);

    const trigger = modeButton()!;
    expect(trigger).not.toBeNull();
    expect(trigger.textContent).toContain("Work");
    expect(trigger.getAttribute("data-tauri-drag-region")).toBe("false");

    // 打开菜单：仅两项且当前项带选中态
    await act(async () => trigger.click());
    const options = Array.from(document.body.querySelectorAll<HTMLButtonElement>('[role="option"]'));
    expect(options.map((el) => el.textContent?.trim())).toEqual(["Work", "OPS"]);
    expect(options[0].getAttribute("aria-selected")).toBe("true");
    expect(options[1].getAttribute("aria-selected")).toBe("false");

    // 重复选择当前模式：关闭菜单且不重新初始化
    const spyOpen = vi.spyOn(useExtremeStore.getState(), "openExtremeMode");
    const spyExit = vi.spyOn(useExtremeStore.getState(), "exit");
    await act(async () => options[0].click());
    expect(document.body.querySelector('[role="listbox"]')).toBeNull();
    expect(spyOpen).not.toHaveBeenCalled();
    expect(spyExit).not.toHaveBeenCalled();
    spyOpen.mockRestore();
    spyExit.mockRestore();

    // Esc 关闭后焦点回到触发按钮
    await act(async () => trigger.click());
    const menu = document.body.querySelector<HTMLElement>(".select-menu")!;
    expect(menu).not.toBeNull();
    await act(async () => {
      menu.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(document.body.querySelector('[role="listbox"]')).toBeNull();
    expect(document.activeElement).toBe(trigger);

    // 键盘 ArrowDown + Enter 切到普通模式
    await act(async () => trigger.click());
    const menu2 = document.body.querySelector<HTMLElement>(".select-menu")!;
    await act(async () => {
      menu2.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    });
    await act(async () => {
      menu2.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    expect(useExtremeStore.getState().active).toBe(false);
    expect(trigger.textContent).toContain("OPS");

    // 中英文使用相同的模式名
    await act(async () => {
      await i18n.changeLanguage("en");
    });
    expect(trigger.textContent).toContain("OPS");
    await act(async () => trigger.click());
    const labels = Array.from(document.body.querySelectorAll('[role="option"]'), (el) => el.textContent?.trim());
    expect(labels).toEqual(["Work", "OPS"]);
  });

  it("Logo 随模式切换：普通模式用 logo.png，超能模式挂载电光组件，离开时卸载，减少动态时回退静态", async () => {
    await render("ssh", false);
    expect(holder.querySelector('header img[src="/logo.png"]')).not.toBeNull();
    expect(holder.querySelector('[data-testid="extreme-logo-electric"]')).toBeNull();

    // 切到超能模式：挂载电光 Logo
    await act(async () => {
      useExtremeStore.getState().openExtremeMode();
    });
    expect(holder.querySelector('[data-testid="extreme-logo-electric"]')).not.toBeNull();
    expect(holder.querySelector('header img[src="/logo.png"]')).toBeNull();

    // 切回普通模式：卸载电光 Logo
    await act(async () => {
      useExtremeStore.getState().exit();
    });
    expect(holder.querySelector('[data-testid="extreme-logo-electric"]')).toBeNull();
    expect(holder.querySelector('header img[src="/logo.png"]')).not.toBeNull();

    // 系统减少动态效果时，超能模式也显示静态 Logo
    const originalMatchMedia = window.matchMedia;
    Object.defineProperty(window, "matchMedia", {
      configurable: true,
      value: (query: string) => ({
        matches: query.includes("prefers-reduced-motion"),
        media: query,
        addEventListener: () => {},
        removeEventListener: () => {},
      }),
    });
    try {
      act(() => root.unmount());
      root = createRoot(holder);
      useExtremeStore.getState().openExtremeMode();
      await render("ssh", false);
      expect(holder.querySelector('[data-testid="extreme-logo-electric"]')).toBeNull();
      expect(holder.querySelector('header img[src="/logo.png"]')).not.toBeNull();
    } finally {
      Object.defineProperty(window, "matchMedia", {
        configurable: true,
        value: originalMatchMedia,
      });
    }
  });

  it("切换模式走 exit() 保留超能工作区与草稿，不调用 close()，且顶栏无「返回普通终端」按钮", async () => {
    await i18n.changeLanguage("zh-CN");
    useExtremeStore.getState().enter("srv-1", "prod-web", "sess-1", "root@10.0.0.1:22");
    const wsId = useExtremeStore.getState().ensureWorkspace()!;
    useExtremeStore.getState().setDraftText("检查 nginx 配置");
    useExtremeStore.getState().setPaneView("split");
    await render("ssh", false);

    // 无论侧栏是否展开，顶栏都不重复显示连接信息，切换不影响当前会话。
    for (const collapsed of [false, true]) {
      await act(async () => useExtremeStore.getState().setRailCollapsed(collapsed));
      expect(holder.textContent).not.toContain("prod-web");
      expect(holder.textContent).not.toContain("root@10.0.0.1:22");
      expect(useExtremeStore.getState().sessionId).toBe("sess-1");
      expect(holder.querySelector('[data-testid="dev-version"]')?.textContent).toContain(`v${version}`);
    }
    expect(holder.querySelector('[aria-label*="返回"]')).toBeNull();
    expect(holder.querySelector('[aria-label="任务历史"]')).not.toBeNull();
    expect(holder.querySelector('[aria-label="收起远程工作区"]')).not.toBeNull();

    // 点任务历史与远程工作区开关能驱动 store
    await act(async () => {
      holder.querySelector<HTMLButtonElement>('[aria-label="任务历史"]')!.click();
      holder.querySelector<HTMLButtonElement>('[aria-label="收起远程工作区"]')!.click();
    });
    expect(useExtremeStore.getState().historyOpen).toBe(true);
    expect(useExtremeStore.getState().paneToggleRequest).toBe(1);

    // 通过下拉切换到普通模式：不删对话、不丢草稿和右栏状态
    const closeSpy = vi.spyOn(useExtremeStore.getState(), "close");
    await act(async () => modeButton()!.click());
    const normalOpt = Array.from(document.body.querySelectorAll<HTMLButtonElement>('[role="option"]')).find(
      (el) => el.textContent?.includes("OPS"),
    )!;
    await act(async () => normalOpt.click());

    expect(closeSpy).not.toHaveBeenCalled();
    expect(useExtremeStore.getState().active).toBe(false);
    expect(useExtremeStore.getState().workspaceId).toBe(wsId);
    expect(useExtremeStore.getState().draft).toBe("检查 nginx 配置");
    expect(useExtremeStore.getState().paneView).toBe("split");
    expect(useExtremeStore.getState().workspaces.some((w) => w.id === wsId)).toBe(true);
    // 普通模式下不显示超能上下文按钮，模块标题居中且默认隐藏（仅悬停顶栏时显现）
    expect(holder.querySelector('[aria-label="任务历史"]')).toBeNull();
    const header = holder.querySelector("header")!;
    expect(header.className).toContain("group");
    const moduleTitle = holder.querySelector<HTMLElement>('[data-testid="normal-module-title"]')!;
    expect(moduleTitle).not.toBeNull();
    expect(moduleTitle.className).toContain("left-1/2");
    expect(moduleTitle.className).toContain("-translate-x-1/2");
    expect(moduleTitle.className).toContain("opacity-0");
    expect(moduleTitle.className).toContain("group-hover:opacity-100");
    closeSpy.mockRestore();
  });

  it("冷启动 openExtremeMode：无历史无 SSH 时进欢迎页且不伪造 sessionId 或空对话；有历史时恢复最近对话与草稿", () => {
    // 1. 无历史、无 SSH
    useExtremeStore.getState().openExtremeMode();
    expect(useExtremeStore.getState().active).toBe(true);
    expect(useExtremeStore.getState().workspaceId).toBeNull();
    expect(useExtremeStore.getState().sessionId).toBeNull();
    expect(useExtremeStore.getState().workspaces).toHaveLength(0);

    // 2. 有历史且上一轮退出前在普通模式（active=false），冷启动仍恢复最近有效对话和草稿且不伪造 sessionId
    useExtremeStore.setState({
      active: false,
      workspaceId: null,
      serverId: null,
      server: null,
      serverHost: null,
      sessionId: null,
      draft: "",
      workspaces: [
        {
          id: "ws-older",
          serverKey: "id:srv-a",
          serverId: "srv-a",
          server: "alpha",
          host: "10.0.0.2",
          sessionId: "",
          title: "旧任务",
          messages: [{ id: "m1", role: "user", text: "old" }],
          folders: [],
          draft: "old draft",
          updatedAt: 1000,
        },
        {
          id: "ws-latest",
          serverKey: "id:srv-b",
          serverId: "srv-b",
          server: "beta",
          host: "10.0.0.3",
          sessionId: "",
          title: "最近任务",
          messages: [{ id: "m2", role: "user", text: "check status" }],
          folders: [],
          draft: "继续核对日志",
          updatedAt: 5000,
        },
      ],
    });

    useExtremeStore.getState().openExtremeMode();
    const next = useExtremeStore.getState();
    expect(next.active).toBe(true);
    expect(next.workspaceId).toBe("ws-latest");
    expect(next.server).toBe("beta");
    expect(next.draft).toBe("继续核对日志");
    expect(next.sessionId).toBeNull();
  });

  it("普通模式打开终端、数据库标签与分屏后，来回切换超能模式仍保留原有分屏与标签", async () => {
    const wb = useWorkbenchStore.getState();
    const initialPaneId = wb.focusedPaneId;
    wb.openTab({
      id: "tab-term-1",
      type: "terminal",
      title: "prod-ssh",
      serverId: "srv-1",
      sessionId: "ssh-live-1",
    });
    wb.openTab({
      id: "tab-db-1",
      type: "database",
      title: "prod-mysql",
      profileId: "db-1",
    });
    if (initialPaneId) {
      wb.splitPane(initialPaneId, "vertical");
    }
    const beforeSnapshot = JSON.stringify(useWorkbenchStore.getState().rootPane);

    await render("ssh", false);
    // 切到超能再切回普通
    await act(async () => {
      useExtremeStore.getState().openExtremeMode();
    });
    expect(useExtremeStore.getState().active).toBe(true);
    await act(async () => {
      useExtremeStore.getState().exit();
    });
    expect(useExtremeStore.getState().active).toBe(false);
    expect(JSON.stringify(useWorkbenchStore.getState().rootPane)).toBe(beforeSnapshot);
  });

  it("超能模式文字使用动态渐变：左端同步当前 Logo 颜色，右端预告下一拍 Logo 颜色并循环接力", async () => {
    vi.useFakeTimers();
    try {
      await i18n.changeLanguage("zh-CN");
      useExtremeStore.getState().openExtremeMode();
      await render("ssh", false);

      const logo = () => holder.querySelector<HTMLElement>('[data-testid="extreme-logo-electric"]')!;
      const label = () => holder.querySelector<HTMLElement>('[data-testid="extreme-mode-label"]')!;
      expect(logo()).not.toBeNull();
      expect(label()).not.toBeNull();
      expect(label().className).toContain("extreme-mode-label-gradient");

      const firstLogoColor = logo().dataset.color!;
      const firstFrom = label().dataset.gradFrom!;
      const firstTo = label().dataset.gradTo!;
      const firstNextLogoColor = label().dataset.nextLogoColor!;
      expect(label().dataset.logoColor).toBe(firstLogoColor);
      expect(firstFrom).not.toBe(firstTo);

      // 推进一个轮换周期：上一次右侧预告色接棒成为新的 Logo 颜色与文字左端颜色
      await act(async () => {
        vi.advanceTimersByTime(14000);
      });
      expect(logo().dataset.color).toBe(firstNextLogoColor);
      expect(label().dataset.gradFrom).toBe(firstTo);
      expect(label().dataset.gradTo).not.toBe(firstTo);

      // 切回普通模式：移除动态渐变文案
      await act(async () => {
        useExtremeStore.getState().exit();
      });
      expect(holder.querySelector('[data-testid="extreme-mode-label"]')).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("macOS 使用系统模式选择器和动态侧栏标志，Windows 保留顶栏标志", async () => {
    await i18n.changeLanguage("zh-CN");
    useExtremeStore.getState().openExtremeMode();
    const renderShell = () => root.render(
      <>
        <AppTopBar />
        <ExtremeNavigationRail activePage="home" onOpenPage={() => {}} onItemMouseDown={() => {}} />
        <NavigationRail />
      </>,
    );
    await act(async () => renderShell());
    expect(holder.querySelector('header [data-testid="extreme-logo-electric"]')).not.toBeNull();
    expect(holder.querySelector('[data-testid="mac-rail-logo"]')).toBeNull();

    setUserAgent("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_5) AppleWebKit/605.1.15 Safari/605.1.15");
    await act(async () => renderShell());
    expect(holder.querySelector('header img[src="/logo.png"]')).toBeNull();
    expect(holder.querySelector('header [data-testid="extreme-logo-electric"]')).toBeNull();
    expect(holder.querySelector('[data-testid="mac-rail-logo"] [data-testid="extreme-logo-electric"]')).not.toBeNull();
    expect(holder.querySelector('[data-testid="mac-rail-logo"] img[src="/logo.png"]')).not.toBeNull();
    const mode = holder.querySelector<HTMLSelectElement>('select[data-testid="app-mode-select"]')!;
    expect(mode.value).toBe("extreme");
    await act(async () => {
      mode.value = "normal";
      mode.dispatchEvent(new Event("change", { bubbles: true }));
    });
    expect(useExtremeStore.getState().active).toBe(false);
  });
});
