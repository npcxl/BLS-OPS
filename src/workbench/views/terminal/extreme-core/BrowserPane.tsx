import { useCallback, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { BrandChromeIcon, ChevronLeft, ChevronRight, RefreshCw } from "@/components/icons";
import { ExternalLink } from "@/components/icons/lucide";
import { opsApi } from "@/api/ops-api";
import { toAppError } from "@/lib/app-error";
import { openExternal } from "@/lib/open-external";
import { useExtremeStore } from "@/stores/extreme-store";
import { normalizeBrowserAddress } from "./browser-address";
import { browserViewportBounds } from "./browser-viewport";
import { ExtremeIconButton } from "./ExtremeIconButton";
import "./browser-pane.css";

/**
 * 右栏内置浏览器。
 *
 * 网页由 Rust 侧的**独立子 WebView** 渲染；这里只画工具栏与一块占位区域，
 * 并把占位区域的位置/尺寸同步过去。状态拆成三件事：
 *
 * * `created`：子 WebView 是否已经在后端创建（创建时是隐藏的）；
 * * `generation`：本次挂载 / 本条对话的请求版本，迟到的旧请求一律丢弃；
 * * `visible`：当前是否真的显示。只有布局有效、标签可见、没有弹窗 / 拖动
 *   遮挡，并且 bounds 已经成功落下之后才 show。
 *
 * 外部页面拿不到应用的 Tauri 命令：子 WebView 没有 capability，初始化脚本
 * 还会删掉 `__TAURI_INTERNALS__`。
 */
export function BrowserPane({
  workspaceId,
  url,
  onUrlChange,
  drafts,
  suspended = false,
}: {
  workspaceId: string;
  /** 这条对话上次打开的地址；为空时显示地址输入。 */
  url: string | null;
  onUrlChange: (url: string) => void;
  drafts?: Map<string, string>;
  suspended?: boolean;
}) {
  const { t } = useTranslation();
  const mountId = useId();
  const hostRef = useRef<HTMLDivElement>(null);
  const [address, setAddress] = useState(() => drafts?.get(workspaceId) ?? url ?? "");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [loadingSince, setLoadingSince] = useState<number | null>(null);
  const loading = loadingSince !== null;
  const [loadTimedOut, setLoadTimedOut] = useState(false);
  const [history, setHistory] = useState({ canGoBack: false, canGoForward: false });
  const [modalBlocked, setModalBlocked] = useState(false);
  const modalBlockedRef = useRef(false);
  const paneDragging = useExtremeStore((state) => state.paneDragging);
  const suspendedRef = useRef(suspended);
  suspendedRef.current = suspended;

  const current = useRef("");
  const created = useRef(false);
  const visible = useRef(false);
  const generation = useRef(0);
  const navigationCount = useRef(0);
  /** 仅记录因 bounds / show 临时失败挂出的错误，边界恢复后自动收起，避免残留红条。 */
  const transientErrorRef = useRef<string | null>(null);
  const onUrlChangeRef = useRef(onUrlChange);
  onUrlChangeRef.current = onUrlChange;

  const sessionFor = useCallback((token: number) => `${workspaceId}:${mountId}:${token}`, [mountId, workspaceId]);

  const refreshHistory = useCallback(async () => {
    if (!created.current || suspendedRef.current) return;
    const token = generation.current;
    try {
      const next = await opsApi.extremeBrowserHistoryState(sessionFor(token));
      if (token !== generation.current) return;
      setHistory((previous) => previous.canGoBack === next.canGoBack && previous.canGoForward === next.canGoForward ? previous : next);
    } catch {
      // A native view can disappear while a history query is in flight.
    }
  }, [sessionFor]);

  useEffect(() => {
    if (loadingSince === null) return;
    const timer = window.setTimeout(() => {
      setLoadingSince(null);
      setLoadTimedOut(true);
    }, Math.max(0, 30_000 - (Date.now() - loadingSince)));
    return () => window.clearTimeout(timer);
  }, [loadingSince]);

  useEffect(() => {
    if (suspended || !url) return;
    void refreshHistory();
    // In-page routing can change browser history without a document load event.
    const timer = window.setInterval(() => void refreshHistory(), 1200);
    return () => window.clearInterval(timer);
  }, [refreshHistory, suspended, url]);

  /** 占位区域相对窗口客户区的边界；原生子 WebView 用同一套逻辑坐标。 */
  const rectOf = useCallback(() => {
    const node = hostRef.current;
    if (!node) return null;
    if (!node.isConnected || node.offsetParent === null) return null;
    return browserViewportBounds(node.getBoundingClientRect(), window.innerWidth, window.innerHeight);
  }, []);

  const hide = useCallback(async (token = generation.current) => {
    visible.current = false;
    await opsApi.extremeBrowserShow(false, sessionFor(token)).catch(() => undefined);
  }, [sessionFor]);

  /**
   * 只同步边界，不导航、不显示。
   *
   * 返回是否落成功。失败（越界 / 容器太小 / 原生不可用）一律保持隐藏，
   * 并把原因交给右栏显示。
   */
  const syncBounds = useCallback(async (token = generation.current): Promise<boolean> => {
    const rect = rectOf();
    if (!rect) {
      await hide(token);
      return false;
    }
    try {
      await opsApi.extremeBrowserBounds({ ...rect, session: sessionFor(token) });
      if (token === generation.current && transientErrorRef.current) {
        const stale = transientErrorRef.current;
        transientErrorRef.current = null;
        setError((previous) => (previous === stale ? null : previous));
      }
      return true;
    } catch (cause) {
      await hide(token);
      if (token === generation.current) {
        const message = toAppError(cause).message;
        transientErrorRef.current = message;
        setError(message);
      }
      return false;
    }
  }, [hide, rectOf, sessionFor]);

  /** 边界已经有效后才显示；任何异步返回都要核对请求版本。 */
  const showIfPossible = useCallback(
    async (token: number) => {
      if (token !== generation.current) return;
      if (suspendedRef.current || modalBlockedRef.current || useExtremeStore.getState().paneDragging) return;
      if (!created.current) return;
      if (visible.current) return;
      const ok = await syncBounds(token);
      if (!ok || token !== generation.current || suspendedRef.current) return;
      if (modalBlockedRef.current || useExtremeStore.getState().paneDragging) return;
      try {
        await opsApi.extremeBrowserShow(true, sessionFor(token));
      } catch (cause) {
        if (token === generation.current) {
          const message = toAppError(cause).message;
          transientErrorRef.current = message;
          setError(message);
        }
        return;
      }
      if (token !== generation.current || suspendedRef.current || modalBlockedRef.current || useExtremeStore.getState().paneDragging) {
        // 迟到的旧请求不能把网页盖回新对话 / 新标签。
        await hide(token);
        return;
      }
      visible.current = true;
    },
    [hide, sessionFor, syncBounds],
  );

  /** 打开 / 导航到地址；创建时后端只落 bounds 并保持隐藏。 */
  const openAt = useCallback(
    async (target: string) => {
      const token = generation.current;
      const rect = rectOf();
      if (!rect) {
        setError(t("网页区域太小或不可用"));
        return false;
      }
      setBusy(true);
      setError(null);
      setLoadTimedOut(false);
      setLoadingSince(Date.now());
      const navigationBefore = navigationCount.current;
      try {
        if (!created.current) {
          const didNavigate = await opsApi.extremeBrowserOpen({
            url: target,
            workspaceId,
            session: sessionFor(token),
            ...rect,
          });
          if (token !== generation.current) return false;
          created.current = true;
          if (didNavigate === false) setLoadingSince(null);
        } else {
          await opsApi.extremeBrowserNavigate(target, sessionFor(token));
        }
        if (token !== generation.current) return false;
        if (navigationBefore === navigationCount.current) current.current = target;
        await showIfPossible(token);
        void refreshHistory();
        return token === generation.current;
      } catch (cause) {
        if (token !== generation.current) return false;
        created.current = false;
        setLoadingSince(null);
        await hide();
        if (token === generation.current) {
          transientErrorRef.current = null;
          setError(toAppError(cause).message);
        }
        return false;
      } finally {
        if (token === generation.current) setBusy(false);
      }
    },
    [hide, rectOf, refreshHistory, sessionFor, showIfPossible, t, workspaceId],
  );

  /**
   * 切对话 / 换地址：先隐藏旧页面，再按新归属打开。
   *
   * `created` 重置为 false 也意味着下次 open 会重新落一次 bounds；子 WebView
   * 后端会复用同一个 label，不会泄漏窗口。
   */
  const lastWorkspace = useRef(workspaceId);
  useEffect(() => {
    const workspaceChanged = lastWorkspace.current !== workspaceId;
    if (workspaceChanged) {
      lastWorkspace.current = workspaceId;
      generation.current += 1;
      current.current = "";
      created.current = false;
      visible.current = false;
      setBusy(false);
      setError(null);
      setLoadingSince(null);
      setLoadTimedOut(false);
      setHistory({ canGoBack: false, canGoForward: false });
    }
    setAddress(drafts?.get(workspaceId) ?? url ?? "");
    if (!url) {
      void hide();
      return undefined;
    }
    // 同一对话里点链接 / 地址栏导航：当前页面已经在这个地址了，不重开。
    if (!workspaceChanged && url === current.current) return undefined;

    const token = generation.current;
    const frame = requestAnimationFrame(() => {
      if (token === generation.current && !suspendedRef.current) void openAt(url);
    });
    return () => cancelAnimationFrame(frame);
  }, [workspaceId, url, hide, openAt, drafts]);

  const wasSuspended = useRef(false);
  useEffect(() => {
    if (suspended) {
      wasSuspended.current = true;
      void hide();
      return undefined;
    }
    if (!wasSuspended.current) return undefined;
    wasSuspended.current = false;
    const frame = requestAnimationFrame(() => {
      if (created.current) void showIfPossible(generation.current);
      else if (url) void openAt(url);
    });
    return () => cancelAnimationFrame(frame);
  }, [suspended, hide, openAt, showIfPossible, url]);

  // 标签 / 对话卸载：立即隐藏（页面和地址由后端保留，下次复用）。
  useEffect(
    () => () => {
      const token = generation.current;
      generation.current += 1;
      void hide(token);
    },
    [hide],
  );

  // 尺寸 / 位置变化只更新 bounds；不重新导航，也不把已隐藏的网页重新显示。
  useEffect(() => {
    const node = hostRef.current;
    if (!node) return undefined;
    const onResize = () => {
      if (!created.current) return;
      if (visible.current) void syncBounds();
      else void showIfPossible(generation.current);
    };
    const observer = new ResizeObserver(onResize);
    observer.observe(node);
    window.addEventListener("resize", onResize);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", onResize);
    };
  }, [showIfPossible, syncBounds]);

  // 拖动期间临时隐藏；边界落定后再显示（地址与页面都在）。
  useEffect(() => {
    if (!created.current) return undefined;
    if (paneDragging) {
      void hide();
      return undefined;
    }
    const token = generation.current;
    const frame = requestAnimationFrame(() => {
      void showIfPossible(token);
    });
    return () => cancelAnimationFrame(frame);
  }, [hide, paneDragging, showIfPossible]);

  // 外部导航（点网页里的链接 / 重定向）：地址栏跟上，并按对话记住。
  useEffect(() => {
    let disposed = false;
    const unlisten = listen<{ url: string; session: string }>(
      "extreme-browser-navigated",
      (event) => {
        const { url: next, session } = event.payload ?? {};
        if (disposed || typeof next !== "string" || !/^https?:\/\//i.test(next)) return;
        // 事件必须属于**当前对话 + 当前请求版本**：旧页面 / 旧对话的迟到导航不能盖回来。
        if (session !== sessionFor(generation.current)) return;
        navigationCount.current += 1;
        if (current.current.split("#", 1)[0] !== next.split("#", 1)[0]) {
          setLoadingSince(Date.now());
          setLoadTimedOut(false);
        }
        setAddress(drafts?.get(workspaceId) ?? next);
        current.current = next;
        onUrlChangeRef.current(next);
      },
    ).catch(() => undefined);
    return () => {
      disposed = true;
      void unlisten.then((stop) => stop?.());
    };
  }, [sessionFor, drafts, workspaceId]);

  useEffect(() => {
    let disposed = false;
    const unlisten = listen<{ session: string; loading: boolean }>("extreme-browser-load", (event) => {
      if (disposed || event.payload?.session !== sessionFor(generation.current)) return;
      setLoadingSince(event.payload.loading ? Date.now() : null);
      setLoadTimedOut(false);
      if (!event.payload.loading) void refreshHistory();
    }).catch(() => undefined);
    return () => {
      disposed = true;
      void unlisten.then((stop) => stop?.());
    };
  }, [refreshHistory, sessionFor]);

  /*
   * Modal 会盖在主 WebView 上，但子 WebView 是原生同级视图，会浮在最上面。
   * 监听 `aria-modal` 对话框：出现就隐藏网页，关掉再显示。
   */
  useEffect(() => {
    let frame = 0;
    const sync = () => {
      frame = 0;
      const blocked = Boolean(document.querySelector('[role="dialog"][aria-modal="true"]'));
      modalBlockedRef.current = blocked;
      setModalBlocked((value) => (value === blocked ? value : blocked));
    };
    const schedule = () => {
      if (frame) return;
      frame = requestAnimationFrame(sync);
    };
    const observer = new MutationObserver(schedule);
    observer.observe(document.body, { childList: true, subtree: true });
    schedule();
    return () => {
      observer.disconnect();
      if (frame) cancelAnimationFrame(frame);
    };
  }, []);

  useEffect(() => {
    if (!created.current) return undefined;
    if (modalBlocked) {
      void hide();
      return undefined;
    }
    const token = generation.current;
    const frame = requestAnimationFrame(() => {
      void showIfPossible(token);
    });
    return () => cancelAnimationFrame(frame);
  }, [hide, modalBlocked, showIfPossible]);

  const navigate = async (raw: string) => {
    const next = normalizeBrowserAddress(raw);
    if (next) drafts?.delete(workspaceId);
    if (!next) {
      setError(t("请输入有效的 HTTP 或 HTTPS 网址。"));
      return;
    }
    if (!created.current) {
      if (await openAt(next)) onUrlChange(current.current || next);
      return;
    }

    const token = generation.current;
    setBusy(true);
    setError(null);
    setLoadTimedOut(false);
    setLoadingSince(Date.now());
    const navigationBefore = navigationCount.current;
    try {
      await opsApi.extremeBrowserNavigate(next, sessionFor(token));
      if (token !== generation.current) return;
      if (navigationBefore === navigationCount.current) {
        current.current = next;
        onUrlChange(next);
      }
      await showIfPossible(token);
    } catch (cause) {
      if (token !== generation.current) return;
      setLoadingSince(null);
      transientErrorRef.current = null;
      setError(toAppError(cause).message);
    } finally {
      if (token === generation.current) setBusy(false);
    }
  };

  const runBrowserAction = async (action: () => Promise<void>, showProgress = false) => {
    const token = generation.current;
    transientErrorRef.current = null;
    setError(null);
    if (showProgress) {
      setBusy(true);
      setLoadingSince(Date.now());
      setLoadTimedOut(false);
    }
    try {
      await action();
    } catch (cause) {
      if (token === generation.current) {
        if (showProgress) setLoadingSince(null);
        transientErrorRef.current = null;
        setError(toAppError(cause).message);
      }
    } finally {
      if (showProgress && token === generation.current) setBusy(false);
    }
  };

  const loadedAddress = url && current.current ? current.current : null;

  return (
    <div className="extreme-browser flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
      <div className="extreme-browser-toolbar" data-busy={busy || loading}>
        <div className="extreme-browser-navigation">
          <ExtremeIconButton
            label={t("后退")}
            icon={ChevronLeft}
            disabled={!loadedAddress || busy || !history.canGoBack}
            onClick={() => void runBrowserAction(() => opsApi.extremeBrowserHistory(-1, sessionFor(generation.current)))}
          />
          <ExtremeIconButton
            label={t("前进")}
            icon={ChevronRight}
            disabled={!loadedAddress || busy || !history.canGoForward}
            onClick={() => void runBrowserAction(() => opsApi.extremeBrowserHistory(1, sessionFor(generation.current)))}
          />
          <ExtremeIconButton
            label={t("刷新")}
            icon={RefreshCw}
            disabled={!loadedAddress || busy}
            onClick={() => void runBrowserAction(() => opsApi.extremeBrowserReload(sessionFor(generation.current)), true)}
          />
        </div>
        <form
          className="extreme-browser-address"
          onSubmit={(event) => {
            event.preventDefault();
            if (busy) return;
            void navigate(address);
          }}
        >
          <span aria-hidden="true"><BrandChromeIcon size={14} /></span>
          <input
            value={address}
            onChange={(event) => {
              drafts?.set(workspaceId, event.target.value);
              setAddress(event.target.value);
            }}
            onFocus={(event) => event.currentTarget.select()}
            onKeyDown={(event) => {
              if (event.key !== "Escape" || event.nativeEvent.isComposing) return;
              event.stopPropagation();
              drafts?.delete(workspaceId);
              setAddress(url ?? "");
              event.currentTarget.blur();
            }}
            type="text"
            inputMode="url"
            autoComplete="off"
            autoCapitalize="none"
            placeholder={t("输入网址，回车打开")}
            aria-label={t("浏览器地址")}
            spellCheck={false}
          />
        </form>
        <ExtremeIconButton
          label={t("在默认浏览器中打开")}
          icon={ExternalLink}
          disabled={!loadedAddress}
          onClick={() => {
            if (!loadedAddress) return;
            void runBrowserAction(async () => {
              if (!(await openExternal(loadedAddress))) {
                throw new Error(t("无法打开默认浏览器"));
              }
            });
          }}
        />
      </div>

      {error && (
        <p
          role="status"
          className="border-b border-danger/40 bg-danger/10 px-2 py-1 text-10 text-danger"
        >
          {error}
        </p>
      )}
      {/^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])([:/]|$)/i.test(current.current || address) && (
        <p
          role="status"
          className="border-b border-warning/40 bg-warning/10 px-2 py-1 text-10 text-warning"
        >
          {t(
            "这是桌面客户端的本机地址；要访问服务器自己的 127.0.0.1，请先建立端口转发或改用可访问的地址。",
          )}
        </p>
      )}
      {loading && <span role="status" className="sr-only">{t("加载中…")}</span>}
      {loadTimedOut && !error && (
        <p role="status" className="border-b border-line px-2 py-1 text-11 text-fg-muted">
          {t("网页仍未报告加载完成，可刷新重试。")}
        </p>
      )}

      <div ref={hostRef} className="relative min-h-0 flex-1 bg-surface-2">
        {!url && (
          <div className="extreme-browser-empty">
            <span aria-hidden="true"><BrandChromeIcon size={24} /></span>
            <span>{t("网址会在这里打开；也可以直接输入地址。")}</span>
          </div>
        )}
      </div>
    </div>
  );
}
