import { useState } from "react";
import { ErrorBoundary } from "@/components/ErrorBoundary";
import { SplashScreen } from "@/components/ui/SplashScreen";
import { useTrayLabels } from "@/hooks/use-tray-labels";
import { useWindowsFirstFrame } from "@/hooks/use-windows-first-frame";
import { AppTopBar } from "@/workbench/AppTopBar";
import { Workbench } from "@/workbench/Workbench";
import { ExtremeCoreView } from "@/workbench/views/terminal/extreme-core/ExtremeCoreView";
import { DetachedSqlWindow } from "@/workbench/views/database/DetachedSqlWindow";
import { isDetachedSqlWindow } from "@/workbench/views/database/detached-sql";
import { useExtremeStore } from "@/stores/extreme-store";
import { useExtremeSettingsStore } from "@/stores/extreme-settings-store";

/** App root — spec §72. */
export default function App() {
  // 独立 SQL 窗口只渲染查询页，不加载整个工作台。
  if (isDetachedSqlWindow()) {
    return (
      <ErrorBoundary>
        <DetachedSqlWindow />
      </ErrorBoundary>
    );
  }
  return <MainApp />;
}

function MainApp() {
  useWindowsFirstFrame();
  // 托盘菜单文案跟随界面语言（点 X 隐藏到托盘，托盘里恢复/退出）。
  useTrayLabels();
  // 开屏动画盖在主窗口上：主工作台照常挂载加载数据，动画结束淡出
  // 后卸载 Splash，不阻塞启动。
  const [splash, setSplash] = useState(true);
  const extremeActive = useExtremeStore((state) => state.active);
  const extremeAppearance = useExtremeSettingsStore((state) => state.appearance);
  return (
    <ErrorBoundary>
      {splash && <SplashScreen onFinished={() => setSplash(false)} />}
      {/*
       * 统一应用外壳：窗口内只渲染一套标题栏与窗口控制按钮。
       * 普通工作台与超能工作台共享该标题栏并排布在下方；切换模式时底层
       * Workbench 始终保持挂载，SSH 会话、数据库标签与分屏现场完整保留。
       */}
      <div
        className="app-shell flex h-full min-h-0 flex-col overflow-hidden text-fg"
        data-extreme-appearance={extremeActive ? extremeAppearance : undefined}
      >
        <AppTopBar />
        <div className="relative min-h-0 flex-1">
          <Workbench hidden={extremeActive} />
          <ExtremeCoreView />
        </div>
      </div>
    </ErrorBoundary>
  );
}
