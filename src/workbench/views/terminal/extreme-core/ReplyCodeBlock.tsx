import { createContext, isValidElement, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Check, Copy, Terminal } from "@/components/icons";
import { Tooltip } from "@/components/ui/tooltip";
import { copyTextWithFeedback } from "@/lib/clipboard-feedback";

export const ReplyTerminalContext = createContext<(() => void) | undefined>(undefined);

const SHELL_LANGUAGES = new Set([
  "bash",
  "sh",
  "shell",
  "zsh",
  "fish",
  "ksh",
  "ash",
  "dash",
  "console",
  "terminal",
]);

function extractCodeLanguage(children: ReactNode): string {
  if (!isValidElement<{ className?: string; lang?: string }>(children)) return "";
  const { className, lang } = children.props;
  if (typeof lang === "string" && lang.trim()) return lang.trim();
  return /\blanguage-([a-z0-9_+#.-]+)/i.exec(className ?? "")?.[1]?.toLowerCase() ?? "";
}

export function ReplyCodeBlock({ children }: { children?: ReactNode }) {
  const { t } = useTranslation();
  const openTerminal = useContext(ReplyTerminalContext);
  const codeRef = useRef<HTMLPreElement>(null);
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number>(0);
  const language = extractCodeLanguage(children);

  useEffect(() => () => window.clearTimeout(timerRef.current), []);

  return (
    <div className="extreme-core-reply-code">
      <div className="extreme-core-reply-code-head">
        <span className="extreme-core-reply-code-lang">{language || "text"}</span>
        <div className="extreme-core-reply-code-actions">
          {openTerminal && SHELL_LANGUAGES.has(language.toLowerCase()) && (
            <Tooltip label={t("打开终端")}>
              <button type="button" className="extreme-core-reply-copy" aria-label={t("打开终端")} onClick={openTerminal}>
                <Terminal size={12} />
                <span>{t("打开终端")}</span>
              </button>
            </Tooltip>
          )}
          <Tooltip label={copied ? t("已复制") : t("复制代码")}>
            <button
              type="button"
              className="extreme-core-reply-copy"
              aria-label={t("复制代码")}
              onClick={() => {
                const text = codeRef.current?.textContent;
                if (!text) return;
                void copyTextWithFeedback(text);
                setCopied(true);
                window.clearTimeout(timerRef.current);
                timerRef.current = window.setTimeout(() => setCopied(false), 1600);
              }}
            >
              {copied ? <Check size={12} strokeWidth={2.5} className="text-success" /> : <Copy size={12} />}
              <span>{copied ? t("已复制") : t("复制")}</span>
            </button>
          </Tooltip>
        </div>
      </div>
      <pre ref={codeRef} className="select-menu">{children}</pre>
    </div>
  );
}
