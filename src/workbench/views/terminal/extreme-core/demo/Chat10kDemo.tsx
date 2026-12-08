/**
 * 10,000 条超长对话懒加载 + 预加载交互压测 Demo（仅在 `?view=chat-10k-demo` 时按需加载）。
 *
 * 直接挂载生产级 `ChatColumn`（`MessageList` + `MessageTimeline` + `useChatScroll`），
 * 实时展示挂载轮次数、DOM 节点数、FPS、帧耗时，并支持一键跳转、连续滚动压测与流式追加验证。
 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ExtremeMessage } from "@/stores/extreme-store";
import { ChatColumn } from "../view/ChatColumn";
import { useChatScroll } from "../use-chat-scroll";
import type { MessageWindowController, MessageWindowStats } from "../use-message-window";
import "../extreme-core.css";

const NOOP = () => undefined;
const NOOP_ASYNC = async () => undefined;
const NOOP_OPEN = async () => false;

/** 生成 N 条逼真的混合运维对话（包含段落、列表、表格、代码块与路径）。 */
export function buildDemoMessages(totalMessages: number): ExtremeMessage[] {
  const count = Math.max(2, totalMessages);
  const messages = new Array<ExtremeMessage>(count);
  const baseTime = Date.now() - count * 12_000;

  for (let i = 0; i < count; i += 1) {
    const turnNo = Math.floor(i / 2) + 1;
    const isUser = i % 2 === 0;
    const createdAt = baseTime + i * 12_000;

    if (isUser) {
      messages[i] = {
        id: `demo-u-${turnNo}`,
        role: "user",
        createdAt,
        text: `第 ${turnNo} 轮巡检：检查节点 node-${(turnNo % 12) + 1} 的 Nginx、Docker 与磁盘使用情况`,
      };
      continue;
    }

    const shape = turnNo % 5;
    let text: string;
    if (shape === 0) {
      text = [
        `### 第 ${turnNo} 轮状态汇总`,
        "",
        "| 服务 | 状态 | 监听端口 | 配置文件 |",
        "| --- | --- | --- | --- |",
        `| nginx | running | 80, 443 | /etc/nginx/conf.d/site-${turnNo % 8}.conf |`,
        `| api-gateway | running | 8080 | /opt/bls-ops/gateway.yaml |`,
        `| redis | running | 6379 | /etc/redis/redis.conf |`,
        "",
        "各项指标均处于正常阈值内，无错误日志新增。",
      ].join("\n");
    } else if (shape === 1) {
      text = [
        `已完成第 **${turnNo}** 轮诊断，关键命令与结果如下：`,
        "",
        "```bash",
        `systemctl is-active nginx docker && df -h /opt/bls-ops`,
        `# active | active | 12.4G / 40G (31%)`,
        "```",
        "",
        "回滚备份目录 `/opt/bls-ops/dist.bak-latest` 校验完整。",
      ].join("\n");
    } else if (shape === 2) {
      text = [
        `**第 ${turnNo} 轮核对结论**：`,
        `- 进程存活：\`nginx\`、\`dockerd\`、\`node-exporter\` 均正常；`,
        `- 磁盘占用：\`/var/log\` 约 ${180 + (turnNo % 90)}MB，未触发清理水位；`,
        `- 响应延迟：本机 \`127.0.0.1:443\` 返回 \`HTTP 200\`，耗时 ${8 + (turnNo % 15)}ms。`,
      ].join("\n");
    } else if (shape === 3) {
      text = `第 ${turnNo} 轮快速复核完成：配置 \`/etc/nginx/nginx.conf\` 语法通过，\`docker ps\` 共 ${3 + (turnNo % 6)} 个健康容器，内存占用 ${42 + (turnNo % 25)}%。`;
    } else {
      text = [
        `已完成节点 **node-${(turnNo % 12) + 1}**（第 ${turnNo} 轮）的日志与端口抽检。`,
        "",
        `1. 访问日志 \`/var/log/nginx/access.log\` 最近 5 分钟状态码全部为 \`200/206\`；`,
        `2. 容器卷挂载目录 \`/data/containers/app-${turnNo % 10}\` 读写权限正常（\`755/644\`）；`,
        `3. 证书有效期剩余 ${60 + (turnNo % 30)} 天，暂无需续签。`,
      ].join("\n");
    }

    messages[i] = {
      id: `demo-a-${turnNo}`,
      role: "assistant",
      createdAt,
      model: "deepseek-flash",
      text,
    };
  }
  return messages;
}

interface StressSummary {
  frames: number;
  avgWorkMs: number;
  p95WorkMs: number;
  maxWorkMs: number;
  avgFrameMs: number;
  fps: number;
  throttledByBackground: boolean;
  maxMountedTurns: number;
  maxTimelineTicks: number;
}

export function Chat10kDemo() {
  const [scale, setScale] = useState(10_000);
  const [messages, setMessages] = useState<ExtremeMessage[]>(() => buildDemoMessages(10_000));
  const [asking, setAsking] = useState(false);
  const [windowStats, setWindowStats] = useState<MessageWindowStats | null>(null);
  const [domStats, setDomStats] = useState({ chatNodes: 0, timelineTicks: 0 });
  const [mountMs, setMountMs] = useState(0);
  const [liveFps, setLiveFps] = useState(60);
  const [stressRunning, setStressRunning] = useState(false);
  const [stressSummary, setStressSummary] = useState<StressSummary | null>(null);

  const mountStartRef = useRef(performance.now());
  const windowControllerRef = useRef<MessageWindowController | null>(null);
  const scroll = useChatScroll(true, true);

  const rebuildScale = useCallback((nextScale: number) => {
    mountStartRef.current = performance.now();
    setScale(nextScale);
    setStressSummary(null);
    setAsking(false);
    setMessages(buildDemoMessages(nextScale));
  }, []);

  // 测量切规模 / 首屏落位耗时，并滚到底部展示最新消息。
  useLayoutEffect(() => {
    scroll.scrollToBottom();
    const frame = requestAnimationFrame(() => {
      setMountMs(Math.round((performance.now() - mountStartRef.current) * 10) / 10);
    });
    return () => cancelAnimationFrame(frame);
  }, [scale, scroll.scrollToBottom]);

  // 实时统计 DOM 节点数与时间轴刻度数。
  useEffect(() => {
    const sampleDom = () => {
      const chatRoot = scroll.ref.current?.querySelector(".extreme-core-messages");
      const chatNodes = chatRoot ? chatRoot.querySelectorAll("*").length : 0;
      const timelineTicks = document.querySelectorAll("[data-line-item]").length;
      setDomStats((prev) =>
        prev.chatNodes === chatNodes && prev.timelineTicks === timelineTicks
          ? prev
          : { chatNodes, timelineTicks },
      );
    };
    sampleDom();
    const timer = window.setInterval(sampleDom, 250);
    return () => window.clearInterval(timer);
  }, [scroll.ref, windowStats]);

  // 轻量 FPS 监视器（每秒刷新一次）。
  useEffect(() => {
    let frames = 0;
    let last = performance.now();
    let raf = 0;
    const loop = (now: number) => {
      frames += 1;
      if (now - last >= 500) {
        setLiveFps(Math.round((frames * 1000) / (now - last)));
        frames = 0;
        last = now;
      }
      raf = requestAnimationFrame(loop);
    };
    raf = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(raf);
  }, []);

  const jumpTop = useCallback(() => {
    scroll.stick.current = false;
    windowControllerRef.current?.jumpToTurnIndex(0);
  }, [scroll.stick]);

  const jumpMid = useCallback(() => {
    scroll.stick.current = false;
    const mid = Math.floor(messages.length / 4);
    windowControllerRef.current?.jumpToTurnIndex(mid);
  }, [messages.length, scroll.stick]);

  const jumpBottom = useCallback(() => {
    windowControllerRef.current?.jumpToBottom();
    scroll.scrollToBottom({ smooth: false });
  }, [scroll]);

  // 连续滚动压测：向上高速滚 24 步 → 跳到中段继续向上滚 20 步 → 跳到顶部 → 向下高速滚 20 步 → 回到末尾。
  // 同时记录「单帧真实脚本+布局耗时（workMs）」与「rAF 帧间隔」，避免后台标签页 1Hz rAF 节流误判主线程性能。
  const runScrollStress = useCallback(() => {
    const scroller = scroll.ref.current;
    if (!scroller || stressRunning) return;
    setStressRunning(true);
    setStressSummary(null);
    scroll.stick.current = false;

    const frameIntervals: number[] = [];
    const workDurations: number[] = [];
    let maxMountedTurns = 0;
    let maxTimelineTicks = 0;
    let step = 0;
    let lastTime = performance.now();
    const totalSteps = 68;

    const tick = (now: number) => {
      const workStart = performance.now();
      const dt = now - lastTime;
      lastTime = now;
      if (step > 0) frameIntervals.push(dt);

      const stats = windowControllerRef.current?.getStats();
      if (stats) maxMountedTurns = Math.max(maxMountedTurns, stats.mountedTurns);
      maxTimelineTicks = Math.max(
        maxTimelineTicks,
        document.querySelectorAll("[data-line-item]").length,
      );

      if (step < 24) {
        scroller.scrollTop = Math.max(0, scroller.scrollTop - 680);
      } else if (step === 24) {
        windowControllerRef.current?.jumpToTurnIndex(Math.floor(messages.length / 4));
      } else if (step < 44) {
        scroller.scrollTop = Math.max(0, scroller.scrollTop - 520);
      } else if (step === 44) {
        windowControllerRef.current?.jumpToTurnIndex(0);
      } else if (step < 64) {
        scroller.scrollTop = Math.min(scroller.scrollHeight, scroller.scrollTop + 720);
      } else {
        windowControllerRef.current?.jumpToBottom();
        scroll.scrollToBottom({ smooth: false });
      }
      // 读取一次 layout 属性，将本次滚动触发的同步样式/布局开销纳入 workMs 实测。
      void scroller.scrollHeight;
      workDurations.push(performance.now() - workStart);

      step += 1;
      if (step <= totalSteps) {
        // 使用 setTimeout(16) + rAF 竞争，避免无头/后台标签页 1Hz rAF 节流把 68 步拉长到 68 秒。
        window.setTimeout(() => tick(performance.now()), 16);
        return;
      }

      const sortedWork = [...workDurations].sort((a, b) => a - b);
      const sumWork = sortedWork.reduce((acc, v) => acc + v, 0);
      const avgWork = sortedWork.length ? sumWork / sortedWork.length : 0;
      const p95Work = sortedWork.length
        ? sortedWork[Math.min(sortedWork.length - 1, Math.floor(sortedWork.length * 0.95))]
        : 0;
      const maxWork = sortedWork.length ? sortedWork[sortedWork.length - 1] : 0;

      const sortedIntervals = [...frameIntervals].sort((a, b) => a - b);
      const avgInterval = sortedIntervals.length
        ? sortedIntervals.reduce((acc, v) => acc + v, 0) / sortedIntervals.length
        : 16;
      const throttledByBackground = avgInterval > 250 && avgWork < 16;
      setStressSummary({
        frames: sortedWork.length,
        avgWorkMs: Math.round(avgWork * 100) / 100,
        p95WorkMs: Math.round(p95Work * 100) / 100,
        maxWorkMs: Math.round(maxWork * 100) / 100,
        avgFrameMs: Math.round(avgInterval * 10) / 10,
        fps: avgInterval > 0 ? Math.min(120, Math.round(1000 / avgInterval)) : 60,
        throttledByBackground,
        maxMountedTurns,
        maxTimelineTicks,
      });
      setStressRunning(false);
    };

    window.setTimeout(() => tick(performance.now()), 16);
  }, [messages.length, scroll, stressRunning]);

  // 模拟在 10,000 条历史之上实时流式追加新回答，验证增量快路径不卡顿。
  const runStreamTest = useCallback(() => {
    if (asking) return;
    windowControllerRef.current?.jumpToBottom();
    scroll.scrollToBottom({ smooth: false });

    const nextTurn = Math.floor(messages.length / 2) + 1;
    const userId = `demo-live-u-${nextTurn}-${Date.now()}`;
    const assistantId = `demo-live-a-${nextTurn}-${Date.now()}`;
    const fullText = [
      `### 第 ${nextTurn} 轮实时流式压测回复`,
      "",
      "当前会话已包含 **10,000+ 条消息**，正在通过窗口化懒加载与方向性预加载保持流畅响应：",
      "",
      "| 指标 | 实测状态 | 说明 |",
      "| --- | --- | --- |",
      "| 挂载轮次 | 严格上限内 | 仅渲染视口与预加载缓冲区 |",
      "| 流式快路径 | O(1) 增量更新 | 不重建历史 5,000 轮偏移表 |",
    ].join("\n");

    setMessages((prev) => [
      ...prev,
      { id: userId, role: "user", createdAt: Date.now(), text: `第 ${nextTurn} 轮：测试万条历史下的流式回复流畅度` },
      { id: assistantId, role: "assistant", createdAt: Date.now(), model: "deepseek-flash", text: "" },
    ]);
    setAsking(true);

    let cursor = 0;
    const timer = window.setInterval(() => {
      cursor = Math.min(fullText.length, cursor + 10);
      const slice = fullText.slice(0, cursor);
      setMessages((prev) => {
        const next = prev.slice();
        const last = next[next.length - 1];
        if (last && last.id === assistantId) {
          next[next.length - 1] = { ...last, text: slice };
        }
        return next;
      });
      if (cursor >= fullText.length) {
        window.clearInterval(timer);
        setAsking(false);
      }
    }, 24);
  }, [asking, messages.length, scroll]);

  const workspaceId = useMemo(() => `demo-workspace-${scale}`, [scale]);

  return (
    <div
      className="extreme-core flex h-screen w-screen flex-col overflow-hidden bg-app text-fg"
      data-welcome="false"
      data-testid="chat-10k-demo"
    >
      <header className="flex flex-wrap items-center justify-between gap-2 border-b border-line bg-surface-1 px-4 py-2.5 text-12">
        <div className="flex flex-wrap items-center gap-3">
          <span className="font-semibold text-fg">超长对话懒加载 / 预加载压测 Demo</span>
          <div className="inline-flex items-center gap-1 rounded-lg border border-line bg-surface-2 p-0.5">
            {[1000, 5000, 10000].map((n) => (
              <button
                key={n}
                type="button"
                data-testid={`demo-scale-${n}`}
                onClick={() => rebuildScale(n)}
                className={`rounded-md px-2 py-0.5 text-11 transition-colors ${
                  scale === n
                    ? "bg-accent text-white"
                    : "text-fg-muted hover:bg-surface-hover hover:text-fg"
                }`}
              >
                {n.toLocaleString()} 条
              </button>
            ))}
          </div>
          <span className="tabular-nums text-fg-muted" data-testid="demo-metrics">
            总消息 <strong className="text-fg">{messages.length.toLocaleString()}</strong> · 挂载轮次{" "}
            <strong className="text-fg" data-testid="demo-mounted-turns">
              {windowStats?.mountedTurns ?? 0} / {windowStats?.totalTurns ?? 0}
            </strong>{" "}
            · 窗口 [{windowStats?.start ?? 0}..{windowStats?.end ?? 0}) · Chat DOM{" "}
            <strong className="text-fg" data-testid="demo-dom-nodes">
              {domStats.chatNodes}
            </strong>{" "}
            · 刻度{" "}
            <strong className="text-fg" data-testid="demo-timeline-ticks">
              {domStats.timelineTicks}
            </strong>{" "}
            · 首屏{" "}
            <strong className="text-fg" data-testid="demo-mount-ms">
              {mountMs}ms
            </strong>{" "}
            · FPS{" "}
            <strong className="text-fg" data-testid="demo-fps">
              {liveFps}
            </strong>
          </span>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            data-testid="demo-jump-top"
            onClick={jumpTop}
            className="rounded-md border border-line bg-surface-2 px-2.5 py-1 text-11 text-fg hover:bg-surface-hover"
          >
            顶部 (#1)
          </button>
          <button
            type="button"
            data-testid="demo-jump-mid"
            onClick={jumpMid}
            className="rounded-md border border-line bg-surface-2 px-2.5 py-1 text-11 text-fg hover:bg-surface-hover"
          >
            中段 (#{Math.floor(messages.length / 2)})
          </button>
          <button
            type="button"
            data-testid="demo-jump-bottom"
            onClick={jumpBottom}
            className="rounded-md border border-line bg-surface-2 px-2.5 py-1 text-11 text-fg hover:bg-surface-hover"
          >
            底部 (#{messages.length})
          </button>
          <button
            type="button"
            data-testid="demo-stress-scroll"
            disabled={stressRunning}
            onClick={runScrollStress}
            className="rounded-md bg-accent px-2.5 py-1 text-11 font-medium text-white hover:opacity-90 disabled:opacity-50"
          >
            {stressRunning ? "压测中…" : "自动滚动压测"}
          </button>
          <button
            type="button"
            data-testid="demo-stream-test"
            disabled={asking}
            onClick={runStreamTest}
            className="rounded-md border border-line bg-surface-2 px-2.5 py-1 text-11 text-fg hover:bg-surface-hover disabled:opacity-50"
          >
            {asking ? "流式输出中…" : "流式追加测试"}
          </button>
        </div>
      </header>

      {stressSummary && (
        <div
          data-testid="demo-stress-summary"
          className="flex flex-wrap items-center gap-4 border-b border-line bg-surface-2 px-4 py-1.5 text-11 tabular-nums text-fg-muted"
        >
          <span className="font-medium text-success">压测完成 ({stressSummary.frames} 步)</span>
          <span>脚本+布局均值 {stressSummary.avgWorkMs}ms</span>
          <span>P95 {stressSummary.p95WorkMs}ms</span>
          <span>峰值 {stressSummary.maxWorkMs}ms</span>
          <span>
            步间隔 {stressSummary.avgFrameMs}ms ({stressSummary.fps} FPS
            {stressSummary.throttledByBackground ? " · 后台节流" : ""})
          </span>
          <span>峰值挂载轮次 {stressSummary.maxMountedTurns}</span>
          <span>峰值时间轴刻度 {stressSummary.maxTimelineTicks}</span>
        </div>
      )}

      <main className="extreme-core-main flex min-h-0 flex-1 flex-col">
        <ChatColumn
          welcome={false}
          scrollRef={scroll.ref}
          stickToBottom={scroll.stick}
          atBottom={scroll.atBottom}
          scrollToBottom={scroll.scrollToBottom}
          messages={messages}
          asking={asking}
          taskRunning={asking}
          attachments={[]}
          sessionTasks={{}}
          openArtifact={NOOP}
          sessionId={null}
          openWorkspaceTarget={NOOP_OPEN}
          resumeTask={NOOP_ASYNC}
          quoteMessage={NOOP}
          editMessage={NOOP}
          retryInterrupted={NOOP}
          resendMessage={NOOP}
          openChanges={NOOP}
          onOpenOutput={NOOP}
          plan={null}
          panelOpen={false}
          setPanelOpen={NOOP}
          executing={false}
          doneCount={0}
          currentStep={null}
          failedStep={null}
          notice={null}
          setNotice={NOOP}
          workspaceId={workspaceId}
          windowControllerRef={windowControllerRef}
          onWindowStats={setWindowStats}
        />
      </main>
    </div>
  );
}

export default Chat10kDemo;
