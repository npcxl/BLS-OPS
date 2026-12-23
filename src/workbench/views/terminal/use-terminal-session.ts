import { terminalAppearance } from "@/platform/macos/terminal";
import { useEffect, useRef, type Dispatch, type RefObject, type SetStateAction } from "react";
import { listen } from "@tauri-apps/api/event";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal, type IMarker } from "@xterm/xterm";
import { opsApi } from "@/api/ops-api";
import { sshClosedEvent, sshOutputEvent, sshStderrEvent } from "@/lib/events";
import type { SessionStatus } from "@/stores/session-store";
import type { LineEditor } from "@/lib/terminal-line-editor";
import { invalidateDirectoryCache } from "./completion/remote-listing";
import { invalidateDockerCache } from "./completion/providers/docker-resource";
import { invalidateServiceCache } from "./completion/providers/service";
import { invalidateProcessCache } from "./completion/providers/process";
import { invalidateEnvironmentCache } from "./use-server-environment";
import type { CommandBoundaryParser } from "./command-boundary";
import type { RemoteCwdTracker } from "./remote-cwd";
import { isCommandNotFoundOutput } from "./terminal-output-clean";
import { writeOutputParts } from "./terminal-output-pipeline";
import type { Phase } from "./terminal-phase";
import { terminalTheme } from "./theme";
import type { RenderOutcome, TerminalCommandCoordinator } from "./TerminalCommandCoordinator";

/**
 * 会话 hook 需要的一切外部依赖。
 *
 * 全是 ref / setState / 稳定回调 —— 因此 hook 内部用 `hostRef` 读**最新**
 * 的一份（xterm 实例只创建一次，它的闭包不能持有首帧的旧函数）。
 */
export interface TerminalSessionHost {
  containerRef: RefObject<HTMLDivElement | null>;
  terminalRef: RefObject<Terminal | null>;
  fitRef: RefObject<FitAddon | null>;
  lineEditorRef: RefObject<LineEditor | null>;
  noteCommand: (command: string) => void;
  sendInput: (data: string) => void;
  boundaryParserRef: RefObject<CommandBoundaryParser | null>;
  cwdTrackerRef: RefObject<RemoteCwdTracker | null>;
  coordinatorRef: RefObject<TerminalCommandCoordinator | null>;
  captureMarkerRef: RefObject<{ marker: IMarker } | null>;
  keyHandlerRef: RefObject<(event: KeyboardEvent) => boolean>;
  sessionId: string;
  hasTarget: boolean;
  consumeTerminalSnapshot: (held: { marker: IMarker } | null) => RenderOutcome;
  updateSuggestAnchor: () => void;
  /**
   * 文件面板跟随：**只有"目录确实变了"才调用**，两个来源 ——
   * 1. OSC 7 上报值发生变化（**主**：shell 自己报的目录，不可能不存在）；
   * 2. `cd` 成功（退出码 0）的确认结果（**备**：给没有 OSC 7 的 shell）。
   * 提交那一刻的**乐观跟随**绝不能用 —— 那会把面板带到打错字 / 不存在的目录上
   * （事故：`~` 下敲 `cd opt`，shell 报 No such file，面板却跳去 `/root/opt`）。
   */
  onCwdConfirmed: (path: string) => void;
  setInAlternate: (value: boolean) => void;
  /**
   * 终端里是否正在跑全屏交互程序（vim/top/less）。
   *
   * 对话式输入下终端默认 `disableStdin`（键盘在底部输入条）；只有交互程序
   * 运行时才把键盘还给终端 —— 否则 vim 完全没法用。
   */
  interactive: boolean;
  setDraft: (value: string) => void;
  setCwd: (value: string | null) => void;
  setPhase: Dispatch<SetStateAction<Phase>>;
  setStatus: (sessionId: string, status: SessionStatus, patch?: { error?: string }) => void;
  connect: () => void;
  /**
   * 传输层断开（`ssh-closed`）。
   *
   * 视图必须自己决定怎么落地：已连接 → "断开"，握手期 → **错误 + 可重试**。
   * hook 里不写死状态，否则握手期中断会永远停在"连接中"。
   */
  onSessionClosed: (reason: string | null) => void;
  removeSession: (sessionId: string) => void;
}

/**
 * xterm 实例的整个生命周期：创建、主题跟随、输入输出接线、缩放、
 * 选区菜单、断开清理。
 *
 * `TerminalView` 只负责组装状态；这里握着"终端与 SSH 会话之间的管道"。
 *
 * 依赖刻意只留 `[hasTarget, sessionId, updateSuggestAnchor]`：换目标/换会话
 * 才重建实例，其余变化一律通过 `hostRef` 读到最新值，**绝不**因为父组件
 * 重渲染就重建终端（会把连接也一起拆掉）。
 */
export function useTerminalSession(host: TerminalSessionHost): void {
  const hostRef = useRef(host);
  hostRef.current = host;
  const { hasTarget, sessionId, updateSuggestAnchor } = host;

  useEffect(() => {
    const container = hostRef.current.containerRef.current;
    if (!container || !hasTarget) return;

    const isDark = document.documentElement.dataset.theme === "dark";
    // 与结果面板共用同一套等宽栈（--font-command-output 的同源变量），
    // 否则终端里的表格和结果快照里的同一份文本会对不齐。
    const terminalFont = getComputedStyle(document.documentElement)
      .getPropertyValue("--font-terminal")
      .trim();
    const instance = new Terminal({
      convertEol: true,
      /*
       * 命令行的斑马条纹用 `registerDecoration`，它在 xterm 里属于 proposed API
       * —— 不开这个开关会直接抛 "You must set the allowProposedApi option to
       * true"，连带把整条命令提交链路打断（表现就是"点了发送没反应"）。
       * 只用于 decoration，不涉及终端核心行为。
       */
      allowProposedApi: true,
      /*
       * **对话式输入**：终端只当输出面板用。
       *
       * 键盘输入走底部输入条（`TerminalComposer`），xterm 不接收 stdin：
       * IME 上屏、方块光标遮字符、行重绘延迟、补全抢键这些问题一次性绕开。
       * 进 vim/top 这类全屏程序时由下面的 effect 临时打开（见 `interactive`）。
       */
      disableStdin: !hostRef.current.interactive,
      cursorBlink: false,
      /*
       * **细竖线光标，不要方块**。
       *
       * xterm 默认 `cursorStyle: "block"`：方块会**整格盖住脚下的字符**，
       * 盖住空格时用户看到的就是"我按了空格，光标还贴在 cd 后面" —— 其实
       * 空格已经进命令行、只是被光标挡住了。竖线不遮字符，空格一按就能看见。
       */
      cursorStyle: "bar",
      cursorWidth: 2,
      fontFamily: terminalFont || undefined,
      fontSize: 13,
      lineHeight: 1.25,
      scrollback: 5000,
      // 右键在本应用里是"菜单"，不是"选词"：xterm 默认会用右键位置上的单词
      // 替换当前选区，表现就是"选了一段，右键后复制到的只有一个词 / 选区没了"。
      rightClickSelectsWord: false,
      theme: terminalTheme(isDark),
    });
    const fit = new FitAddon();
    instance.loadAddon(fit);
    instance.open(container);
    const mac = terminalAppearance(container, instance, fit);
    fit.fit();
    hostRef.current.terminalRef.current = instance;
    hostRef.current.fitRef.current = fit;

    // Follow the app theme live (system theme can change while running).
    const themeObserver = new MutationObserver(() => {
      instance.options.theme = terminalTheme(document.documentElement.dataset.theme === "dark");
      mac?.theme();
    });
    themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });

    // 交互程序（vim/top/less）运行期间：键盘临时还给终端，退出后收回。
    const applyInteractive = (value: boolean) => {
      instance.options.disableStdin = !value;
      instance.options.cursorBlink = value;
      /*
       * **纯输出模式下隐藏 xterm 光标**。
       *
       * 键盘这时在底部输入条，但终端最后一行仍画着一个光标 —— 看起来"这里
       * 能打字"，实际按下去毫无反应（用户反馈的"上面的命令还能有光标，虽然
       * 输入不了"）。光标只在真正接管键盘时（vim/top）才出现。
       */
      instance.element?.classList.toggle("xterm-output-only", !value);
      if (value) instance.focus();
    };
    applyInteractive(hostRef.current.interactive);

    // Claim only the suggestion keys; everything else reaches the shell.
    instance.attachCustomKeyEventHandler((event) => {
      if (event.type !== "keydown") return true;
      return !hostRef.current.keyHandlerRef.current(event);
    });

    const dataSubscription = instance.onData((data) => {
      const host = hostRef.current;
      // Full-screen programs (vim, top, less) take over the screen: the
      // "current line" is no longer a shell command, so suggestions are noise.
      // Sampled on input — entering them always involves a keystroke.
      const alternate = instance.buffer.active.type !== "normal";
      host.setInAlternate(alternate);

      // Forward first. History and completion only observe the byte stream.
      host.sendInput(data);
      if (alternate) {
        host.lineEditorRef.current?.reset();
        host.setDraft("");
        return;
      }
      const editor = host.lineEditorRef.current;
      for (const command of editor?.feed(data) ?? []) host.noteCommand(command);
      host.setDraft(editor?.canComplete ? editor.current : "");
      // 输入会移动光标 → 重算提示面板锚点。
      host.updateSuggestAnchor();
    });

    /*
     * 全屏程序（vim / top / less）的进出**不能再靠按键事件判断**：对话式输入下
     * 键盘不经过 xterm（`disableStdin`），`onData` 根本不会触发 —— 那样一旦进过
     * vim，`inAlternate` 会永远停在 true，输入条被永久禁用（用户看到的"按钮一直
     * 灰、点了没反应"就是这么来的）。
     *
     * 改成监听输出：buffer 切到 alternate 就把键盘还给终端，切回来就收回。
     */
    const bufferSubscription = instance.onWriteParsed(() => {
      const alternate = instance.buffer.active.type !== "normal";
      if (alternate === hostRef.current.interactive) return;
      hostRef.current.setInAlternate(alternate);
      // 进出全屏程序时统一走同一个开关：键盘归属 + 光标显隐一起切。
      applyInteractive(alternate);
    });

    const resizeObserver = new ResizeObserver(() => {
      // While this tab is hidden (display:none) the container measures 0;
      // refitting would collapse the terminal and spam the connection with
      // resize packets. Skip until it is visible again.
      if (container.clientWidth === 0) return;
      try {
        fit.fit();
      } catch {
        return;
      }
      if (instance.cols > 0 && instance.rows > 0) {
        void opsApi.sshResize(sessionId, instance.cols, instance.rows).catch(() => undefined);
      }
      // 缩放 / fit 改变单元格尺寸 → 重算锚点。
      hostRef.current.updateSuggestAnchor();
    });
    resizeObserver.observe(container);

    // 回滚缓冲滚动改变光标在视口中的行 → 重算锚点（rAF 节流）。
    const viewport = container.querySelector<HTMLElement>(".xterm-viewport");
    const onViewportScroll = () => hostRef.current.updateSuggestAnchor();
    viewport?.addEventListener("scroll", onViewportScroll, { passive: true });

    let disposed = false;
    // xterm 解析是**异步**的：instance.write(data, callback) 的 callback 在数据
    // 被解析渲染完才触发（同一实例内 FIFO，stdout/stderr 同一条队列）。快照
    // 必须排在"输出结束之前的所有写入"之后 —— 用这条链把 callback 串起来，
    // 严禁 setTimeout 猜渲染。
    let writeQueue: Promise<void> = Promise.resolve();
    const queueWrite = (text: string): Promise<void> => {
      if (!text) return writeQueue;
      // **必须等上一个 write 渲染完再启动下一个**。
      //
      // 旧写法在 `new Promise` 的 executor 里立即调用 `instance.write()`，
      // 只是把"结果"串成链 —— 100 次调用会在渲染回调一个都没回来时连续提交
      // 100 块数据，xterm 内部照样积压。现在 `instance.write` 只在上一块的
      // 渲染回调触发后才执行，队列长度始终 ≤ 1。
      const done = writeQueue
        .catch(() => undefined)
        .then(
          () =>
            new Promise<void>((resolve) => {
              instance.write(text, () => resolve());
            }),
        );
      writeQueue = done;
      return done;
    };
    /**
     * 处理一段输出：边界解析 → cwd → 协调器 → 写入 xterm。
     *
     * 从原来的 listener 回调体原样抽出，供合并后的批量处理调用。
     */
    const handleOutput = async (output: string): Promise<void> => {
      const host = hostRef.current;
      // 命令边界解析**必须**先于 xterm：剔除受控标记与注入行回显，同时把
      // OSC 133 事件按原始顺序切进 parts —— 文本写终端、事件决定快照时机。
      const parsed =
        host.boundaryParserRef.current?.feed(output) ?? {
          text: output,
          events: [],
          parts: [{ kind: "text", text: output }],
        };
      // OSC 7（shell 自己上报的 cwd）：扫**原始**输出，不受边界解析的剔除
      // 影响 —— 这是 cwd 的最可信来源（优先级 1）。
      const report = host.cwdTrackerRef.current?.feedOutput(sessionId, output) ?? {
        path: null,
        changed: null,
      };
      if (report.path) host.setCwd(report.path);
      // 权威 cwd **变了** → 文件面板跟随（主触发点）：shell 自己报的目录不可能
      // 不存在，失败的 cd 也不会改变上报值 —— 不会把面板带到错的目录。
      if (report.changed) host.onCwdConfirmed(report.changed);
      // 命令结束（OSC 133 D 带真实退出码）：`cd` 成功才更新 cwd，失败不动。
      // 这是**没有 OSC 7 时的兜底**跟随 —— 上面已经跟过的那次会把 pending
      // 作废，所以这里不会重复跟随。
      for (const event of parsed.events) {
        if (event.type === "output_end") {
          const tracker = host.cwdTrackerRef.current;
          // 返回值 = **确认成功的** cd 目标；失败 / 不是 cd → null（面板不动）。
          const confirmed = tracker?.onCommandEnd(sessionId, event.exitCode) ?? null;
          host.setCwd(tracker?.get(sessionId) ?? null);
          if (confirmed) host.onCwdConfirmed(confirmed);
        }
      }
      host.coordinatorRef.current?.onOutput(parsed.text, parsed.events);
      const notFound = isCommandNotFoundOutput(parsed.text);
      const display = (text: string) => (notFound ? `\x1b[31m命令无效：${text}\x1b[0m` : text);

      // 同步抓住本次结束对应的 marker —— 异步渲染期间可能有新命令提交。
      const heldAtEnd = host.captureMarkerRef.current;
      // 写出顺序 = 终端输出流水线（见 terminal-output-pipeline.ts）：
      // D 之前写完并渲染完 → 抓快照 → 才写 D 之后的提示符。
      await writeOutputParts(parsed.parts, {
        write: (text) => queueWrite(display(text)),
        flush: () => writeQueue.catch(() => undefined),
        capture: () =>
          host.coordinatorRef.current?.provideRenderedText(host.consumeTerminalSnapshot(heldAtEnd)),
      });
      // 远程输出（回显/补全回显）也会移动光标；顺带采样 alternate screen。
      host.setInAlternate(instance.buffer.active.type !== "normal");
      host.updateSuggestAnchor();
    };

    /**
     * 输出合并（背压）。
     *
     * 高频输出时 Rust 每收到一块就 emit 一次；前端每块都要做边界解析、cwd
     * 追踪、结果协调和 xterm 写入。把**同一轮事件循环**里的多块拼起来再处理，
     * 能显著减少解析与写入次数。
     *
     * 三条保证：
     * 1. **顺序不变**：按到达顺序 append，OSC 133 边界仍由同一个解析器按序吃；
     * 2. **不无限积累**：超过 [`MAX_PENDING_OUTPUT`] 立刻处理；
     * 3. **不拖慢回显**：用 `setTimeout(0)`（下一轮宏任务）而不是 rAF ——
     *    窗口最小化时 rAF 会暂停，输出就卡住了。输入通道完全不经过这里。
     */
    /**
     * 输出合并 + **跨流顺序保证**。
     *
     * stdout 和 stderr 进**同一个队列**。以前 stdout 被缓冲到下一轮、stderr
     * 立即写：`stdout-A → stderr-B` 会变成 `stderr-B → stdout-A`，日志上下文
     * 直接错乱，命令结果也可能归错。
     *
     * 消费是**串行**的（一条处理完再下一条）：`handleOutput` 内部要等 xterm
     * 渲染完成再抓快照，并发启动多个会打乱快照时机。
     */
    type OutputChunk = { stream: "stdout" | "stderr"; text: string };
    let pending: OutputChunk[] = [];
    let pendingBytes = 0;
    let flushTimer: number | null = null;
    let consumeChain: Promise<void> = Promise.resolve();
    const MAX_PENDING_OUTPUT = 512 * 1024;

    const flushOutput = () => {
      if (flushTimer !== null) {
        window.clearTimeout(flushTimer);
        flushTimer = null;
      }
      if (pending.length === 0) return;
      const chunks = pending;
      pending = [];
      pendingBytes = 0;

      consumeChain = consumeChain
        .catch(() => undefined)
        .then(async () => {
          for (const chunk of chunks) {
            if (disposed) return;
            if (chunk.stream === "stdout") {
              await handleOutput(chunk.text);
            } else {
              // stderr 与 stdout 走同一条写入队列，顺序由这个循环保证。
              hostRef.current.coordinatorRef.current?.onStderr(chunk.text);
              await queueWrite(chunk.text);
            }
          }
        });
    };

    const enqueue = (chunk: OutputChunk) => {
      pending.push(chunk);
      pendingBytes += chunk.text.length;
      // 高水位：立刻处理，绝不靠"等下一帧"兜住无限输出。
      if (pendingBytes >= MAX_PENDING_OUTPUT) {
        flushOutput();
        return;
      }
      if (flushTimer === null) {
        flushTimer = window.setTimeout(flushOutput, 0);
      }
    };

    const unlistenOutput = listen<string>(sshOutputEvent(sessionId), (event) => {
      if (disposed) return;
      enqueue({ stream: "stdout", text: event.payload });
    });

    // stderr 与 stdout 分开解码（Rust 侧两条流各有解码器），但**写入顺序**
    // 由上面的统一队列保证。
    const unlistenStderr = listen<string>(sshStderrEvent(sessionId), (event) => {
      if (disposed) return;
      enqueue({ stream: "stderr", text: event.payload });
    });

    const unlistenClosed = listen<string>(sshClosedEvent(sessionId), (event) => {
      if (disposed) return;
      hostRef.current.onSessionClosed(event.payload?.trim() || null);
    });

    void hostRef.current.connect();

    return () => {
      const host = hostRef.current;
      // 先把最后一批缓冲的输出处理掉（此时 `disposed` 仍为 false），再拆监听：
      // 直接丢弃会让"命令刚结束就关标签"时的最后一行消失。
      flushOutput();
      disposed = true;
      if (flushTimer !== null) {
        window.clearTimeout(flushTimer);
        flushTimer = null;
      }
      resizeObserver.disconnect();
      mac?.dispose();
      themeObserver.disconnect();
      viewport?.removeEventListener("scroll", onViewportScroll);
      dataSubscription.dispose();
      bufferSubscription.dispose();
      void unlistenOutput.then((fn) => fn());
      void unlistenStderr.then((fn) => fn());
      void unlistenClosed.then((fn) => fn());
      void opsApi.sshDisconnect(sessionId).catch(() => undefined);
      host.removeSession(sessionId);
      // 会话结束：该服务器上的目录 / Docker / 服务 / 进程缓存与容器选择全部
      // 失效 —— 重连后环境可能完全不同，留着旧缓存会给出错误的补全。
      invalidateDirectoryCache(sessionId);
      invalidateDockerCache(sessionId);
      invalidateServiceCache();
      invalidateProcessCache();
      invalidateEnvironmentCache(sessionId);
      host.cwdTrackerRef.current?.forget(sessionId);
      instance.dispose();
      host.terminalRef.current = null;
      host.fitRef.current = null;
    };
    // Reconnecting on target change is intentional; `connect` is stable per mount.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hasTarget, sessionId, updateSuggestAnchor]);

  /*
   * 交互程序进出时切换键盘归属：
   * - 普通命令行（`interactive = false`，绝大多数时间）→ `disableStdin`，
   *   键盘归底部输入条；
   * - 进了 vim/top/less（`interactive = true`）→ 键盘还给终端，否则完全没法用。
   *
   * 选项可以运行时改，不需要重建实例（重建会断开 SSH 会话）。
   */
  const interactive = host.interactive;
  useEffect(() => {
    const instance = hostRef.current.terminalRef.current;
    if (!instance) return;
    instance.options.disableStdin = !interactive;
    instance.options.cursorBlink = interactive;
    // 键盘不归终端时把光标也藏起来，避免"看着能打字"。
    instance.element?.classList.toggle("xterm-output-only", !interactive);
    if (interactive) instance.focus();
  }, [interactive]);
}
