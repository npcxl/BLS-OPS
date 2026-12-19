import { createContext, isValidElement, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Check, Copy, Terminal, FileCode2 } from "@/components/icons";
import { DatabaseContext } from "./database-context";
import "./database-code.css";
import { SqlText } from "./SqlText";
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

export function SqlBlock({ sql, allowDraft = true }: { sql: string; allowDraft?: boolean }) {
  return <ReplyCodeBlock allowDraft={allowDraft}><code className="language-sql">{sql}</code></ReplyCodeBlock>;
}

export function ReplyCodeBlock({ children, allowDraft = true }: { children?: ReactNode; allowDraft?: boolean }) {
  const { t } = useTranslation();
  const openTerminal = useContext(ReplyTerminalContext);
  const codeRef = useRef<HTMLPreElement>(null);
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number>(0);
  const language = extractCodeLanguage(children);
  const { task } = useContext(DatabaseContext);
  const isSql = ["sql", "mysql", "postgres", "postgresql", "sqlite", "pgsql"].includes(language);
  const source = isSql && isValidElement<{ children?: ReactNode }>(children) ? children.props.children : undefined;

  useEffect(() => () => window.clearTimeout(timerRef.current), []);

  return (
    <div className="extreme-core-reply-code">
      <div className="extreme-core-reply-code-head">
        <span className="extreme-core-reply-code-lang">{language || "text"}</span>
        <div className="extreme-core-reply-code-actions">
          {allowDraft && isSql && task?.target && !task.redis && <button type="button"
            className="extreme-core-reply-copy" disabled={task.connecting} onClick={() => {
              const text = codeRef.current?.textContent;
              if (text) task.newQuery(text);
            }}><FileCode2 size={12}/>{t("新建查询")}</button>}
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
                void copyTextWithFeedback(text).then(setCopied);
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
      <pre ref={codeRef} className={isSql ? "select-menu extreme-query-code" : "select-menu"}>
        {typeof source === "string" ? <code className="language-sql"><SqlText text={source}/></code> : children}
      </pre>
    </div>
  );
}
