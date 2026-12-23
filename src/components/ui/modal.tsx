import { DialogHost } from "@/platform/macos/DialogHost";
import { onMac } from "@/platform/macos/bridge";
import { NotificationSurface } from "@/components/ui/notification-surface";
import { useCallback, useId, useRef } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { X } from "@/components/icons";
import { cn } from "@/lib/cn";
import { useExiting } from "@/hooks/use-exiting";
import { useOverlayFocusTrap } from "@/hooks/use-overlay-focus-trap";
import { OverlayDepthContext, useOverlayLayer } from "@/components/ui/overlay";

/**
 * 模态框尺寸档位（统一视觉，别再各写各的 width）。
 *
 * - `sm` 360：确认 / 破坏性操作
 * - `md` 480：单列表单、小面板
 * - `lg` 640：连接、导入导出这类多字段表单
 * - `xl` 860：编辑器、详情
 * - `full` 96vw / 1100：超大表格
 *
 * `width` 仍可覆盖（历史调用点用的是具体像素）。
 */
export type ModalSize = "sm" | "md" | "lg" | "xl" | "full";

const SIZE_WIDTH: Record<ModalSize, number | string> = {
  sm: 360,
  md: 480,
  lg: 640,
  xl: 860,
  full: "min(1100px, 96vw)",
};

interface ModalProps {
  open: boolean;
  title: React.ReactNode;
  description?: React.ReactNode;
  /** 历史 API：具体像素宽度，优先于 `size`。 */
  width?: number;
  size?: ModalSize;
  /** Opt-in viewport layout; existing form dialogs retain their dimensions. */
  fullscreen?: boolean;
  /** Use the same native sheet dimensions as FilePreviewModal. */
  filePanel?: boolean;
  /**
   * 扁平卡片外观（确认框用）：无描边与分隔线、12px 圆角、更宽的留白、
   * 标题放大一号，且不显示右上角关闭键（用底部的取消按钮 / Esc）。
   *
   * 参考 Material 3 的确认框：一张干净的卡 + 右下角两颗胶囊按钮，不做
   * "标题栏 + 分隔线 + 内容 + 分隔线 + 按钮" 的九宫格。
   */
  bare?: boolean;
  /** 可选标题前缀图标徽章（确认框风险徽章等），不写入 aria-labelledby 的文本节点。 */
  headerPrefix?: React.ReactNode;
  className?: string;
  /**
   * 关闭入口。`undefined` = 不可关闭（保存中 / 执行中），此时 Esc 与点遮罩
   * 都不会生效，但会被**吞掉**，不会穿透去关掉下层的弹窗。
   */
  onClose?: () => void;
  footer?: React.ReactNode;
  /** 执行中：禁止 Esc / 点遮罩关闭，并给读屏器 aria-busy。 */
  busy?: boolean;
  /** 是否允许点遮罩关闭（默认允许；表单类建议关掉以免误触丢输入）。 */
  closeOnBackdrop?: boolean;
  children: React.ReactNode;
}

/**
 * 居中模态框 —— 全项目唯一的对话框实现。
 *
 * 交互契约（与成熟桌面客户端对齐）：
 * - Esc **只关最上层**（靠 OverlayManager 的打开栈判断），且内部控件已处理过
 *   的 Esc（如编辑器里的查找框）不会被抢走；
 * - 打开时记住原来的焦点，关闭后还回去；Tab 在弹窗内循环，不跑到背后的列表；
 * - 点遮罩关闭，但点面板内部不会（右键菜单也不会穿透）；
 * - `role="dialog" aria-modal="true"`，标题与描述通过 id 关联。
 */
export function Modal({
  open,
  title,
  description,
  width,
  size = "md",
  fullscreen = false,
  filePanel = false,
  bare = false,
  headerPrefix,
  className,
  onClose,
  footer,
  busy = false,
  closeOnBackdrop = true,
  children,
}: ModalProps) {
  const { render, exiting } = useExiting(open, 150);
  const { t } = useTranslation();
  const titleId = useId();
  const descriptionId = useId();
  const panelRef = useRef<HTMLDivElement>(null);
  /** 浮层身份与层级：内层弹窗自动 +1 层，Esc 只归最内层。 */
  const layer = useOverlayLayer(open, "modal");

  /** 关闭请求：busy 时吞掉，绝不误关。 */
  const requestClose = useCallback(() => {
    if (busy || !onClose) return;
    onClose();
  }, [busy, onClose]);

  useOverlayFocusTrap({
    open,
    panelRef,
    layerId: layer.id,
    onRequestClose: requestClose,
  });

  if (onMac() ? !open : !render) return null;

  return createPortal(
    <DialogHost filePanel={filePanel} fitContent={!fullscreen} dismiss={requestClose} closeOnBackdrop={closeOnBackdrop}
      className={cn(
        "fixed inset-0 flex items-center justify-center bg-black/28 px-4 backdrop-blur-[2px]",
        exiting ? "opacity-0 transition-opacity duration-150" : "overlay-scrim",
      )}
      style={{ zIndex: layer.zIndex }}
      onMouseDown={(event) => {
        if (event.target !== event.currentTarget) return;
        if (!closeOnBackdrop) return;
        requestClose();
      }}
      // 浮层内的右键不能穿透到触发它的列表 / 卡片：React 的合成事件沿
      // **组件树**冒泡，portal 到 body 也照样能传到外层 `onContextMenu`，
      // 用户就会在弹窗里右键弹出下面卡片的菜单。
      onContextMenu={(event) => event.stopPropagation()}
    >
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={description ? descriptionId : undefined}
        aria-busy={busy || undefined}
        tabIndex={-1}
        className={cn(
          "flex max-h-[85vh] flex-col overflow-hidden outline-none",
          // 两类弹窗共用同一档圆角（12px），区别只在投影与留白：
          // 普通弹窗是玻璃面板，确认框是一张干净卡片。
          !onMac() && "rounded-panel",
          onMac() ? undefined : bare ? "dialog-plain" : "glass-panel-strong",
          className,
          onMac() ? undefined : exiting
            ? "opacity-0 translate-y-2 scale-[0.985] transition-[opacity,transform] duration-150 ease-out"
            : "overlay-enter",
        )}
        style={fullscreen
          ? { width: "calc(100vw - 32px)", height: "calc(100vh - 32px)", maxHeight: "calc(100vh - 32px)" }
          : { width: width ?? SIZE_WIDTH[size] }}
      >
        <div
          className={cn(
            "flex items-start",
            filePanel && onMac() && "shrink-0",
            bare ? "gap-3 px-6 pb-1 pt-6" : "gap-2 px-5 pb-2 pt-4",
          )}
        >
          {headerPrefix && <div className="shrink-0">{headerPrefix}</div>}
          <div className="min-w-0 flex-1">
            <h2
              id={titleId}
              className={cn(
                "font-semibold tracking-[-0.015em] text-fg",
                bare ? "text-[18px] leading-6" : "text-13",
              )}
            >
              {title}
            </h2>
            {description && (
              <p
                id={descriptionId}
                className={cn(
                  "text-fg-muted",
                  bare ? "mt-2 text-12 leading-6" : "mt-0.5 text-11 leading-relaxed",
                )}
              >
                {description}
              </p>
            )}
          </div>
          {onClose && (
            <button
              type="button"
              aria-label={t("Close")}
              aria-disabled={busy || undefined}
              className={cn(
                "shrink-0 rounded-[8px] p-1 text-fg-subtle transition-colors hover:bg-fg/8 hover:text-fg",
                bare && "-mr-1 -mt-0.5",
                busy && "pointer-events-none opacity-40",
              )}
              onClick={requestClose}
            >
              <X size={bare ? 16 : 14} />
            </button>
          )}
        </div>

        {/* 弹窗内部再开的浮层深度 +1：Esc 先给它，层级也压在上面。 */}
        <div
          className={cn(
            "min-h-0 flex-1 overflow-y-auto",
            bare ? "px-6 pb-5 pt-2" : "px-5 py-3",
          )}
        >
          <OverlayDepthContext.Provider value={layer.childDepth}>
            {children}
          </OverlayDepthContext.Provider>
        </div>

        {footer && (
          <div
            className={cn(
              "flex shrink-0 items-center justify-end gap-2",
              filePanel && onMac() && "flex-wrap",
              bare ? "px-6 pb-6 pt-1" : "px-5 pb-4 pt-2",
            )}
          >
            {footer}
          </div>
        )}
      </div>
    </DialogHost>,
    document.body,
  );
}

/**
 * 历史样式别名。
 *
 * 真正的定义在 `input.tsx`（`controlBase` + 尺寸档位），这里只做转出，
 * 让 30 多个既有调用点继续按原路径引入；新代码请直接用 `<Input>` /
 * `<Select>` / `<SearchField>`，不要再用这两个字符串。
 */
export { fieldClass, selectClass, selectClassSm } from "./input";

/**
 * 表单字段：标签 + 控件 + 提示 + 字段级校验错误。
 *
 * 校验错误必须贴在字段下方（`error`），不要塞进页面顶部的错误条 ——
 * 用户改完一个字段再滚回顶部找原因的体验是灾难。
 */
export function Field({
  label,
  hint,
  error,
  required,
  htmlFor,
  children,
}: {
  label: string;
  hint?: string;
  error?: string | null;
  required?: boolean;
  htmlFor?: string;
  children: React.ReactNode;
}) {
  const invalid = !!error;
  return (
    <label htmlFor={htmlFor} className="flex flex-col gap-1">
      <span className="flex items-center gap-1 text-11 font-medium text-fg-muted">
        {label}
        {required && (
          <span className="text-danger" aria-hidden="true">
            *
          </span>
        )}
      </span>
      {children}
      {invalid && (
        <span role="alert" className="break-words text-11 leading-relaxed text-danger">
          {error}
        </span>
      )}
      {!invalid && hint && <span className="text-11 leading-relaxed text-fg-subtle">{hint}</span>}
    </label>
  );
}

/**
 * 就地错误块：表单里的一次性错误（不是字段校验）。
 *
 * 长错误（后端原文、SQL 报错）必须能换行且限高滚动，绝不能把弹窗撑出屏幕。
 */
export function ErrorText({
  children,
  detail,
  className,
}: {
  children?: React.ReactNode;
  detail?: React.ReactNode;
  className?: string;
}) {
  if (!children && !detail) return null;
  return (
    <NotificationSurface role="alert" className={cn("!p-3", className)}>
      <div className="max-h-40 overflow-y-auto text-11 leading-relaxed break-words text-danger">
        {children}
        {detail && <p className="mt-1 break-words text-10 opacity-80">{detail}</p>}
      </div>
    </NotificationSurface>
  );
}
