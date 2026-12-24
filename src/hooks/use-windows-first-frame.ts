import { useEffect } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { isWindows } from "@/lib/platform";
import { getWindowMaterialState, subscribeWindowTransparency } from "@/lib/window-material";

/** 只在主界面已挂载并且启动主题已落地后显示 Windows 主窗口。 */
export function useWindowsFirstFrame() {
  useEffect(() => {
    if (!isWindows() || !isTauri()) return;

    let frame = 0;
    let sent = false;
    const reveal = () => {
      if (sent) return;
      sent = true;
      clearTimeout(fallback);
      cancelAnimationFrame(frame);
      unsubscribe();
      void invoke("windows_main_ready").catch((error) => {
        console.warn("[main] Unable to signal first frame", error);
      });
    };
    const schedule = () => {
      if (sent || frame || !getWindowMaterialState()) return;
      // 两次回调之间留出一次绘制机会，不等开屏动画结束。
      frame = requestAnimationFrame(() => {
        frame = requestAnimationFrame(reveal);
      });
    };
    const unsubscribe = subscribeWindowTransparency(schedule);
    // 隐藏的 WebView2 有时会暂停 rAF，不能让显示窗口依赖它恢复。
    const fallback = window.setTimeout(reveal, 120);
    schedule();
    return () => {
      clearTimeout(fallback);
      cancelAnimationFrame(frame);
      unsubscribe();
    };
  }, []);
}
