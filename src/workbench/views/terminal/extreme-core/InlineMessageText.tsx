import { useLayoutEffect, useId, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { FileText, Quote, X } from "@/components/icons";
import type { DraftTextCard } from "./chat-context";
import "./inline-message-text.css";

export function DraftTextReference({ card, onRemove }: { card: DraftTextCard; onRemove: () => void }) {
  const { t } = useTranslation();
  const preview = card.text.trim().replace(/\s+/g, " ");
  const Icon = card.kind === "paste" ? FileText : Quote;
  const label = t(card.kind === "paste" ? "粘贴文本" : "引用文本");
  const lines = card.text.split(/\r\n|\r|\n/).length;
  return (
    <div className="extreme-draft-text-reference" onClick={(event) => event.stopPropagation()}>
      <details>
        <summary>
          <Icon size={13} aria-hidden="true" />
          <span>{label} · {t("{{n}} 行", { n: lines })} · {preview.length > 100 ? preview.slice(0, 100) + "…" : preview}</span>
        </summary>
        <div className="extreme-draft-text-original">{card.text}</div>
      </details>
      <button type="button" aria-label={t(card.kind === "paste" ? "移除粘贴文本" : "移除引用")} onClick={onRemove}><X size={13} /></button>
    </div>
  );
}

export function CollapsedMessageText({ text, children }: { text: string; children?: ReactNode }) {
  const { t } = useTranslation();
  const id = useId();
  const bodyRef = useRef<HTMLDivElement>(null);
  const [expanded, setExpanded] = useState(false);
  const [overflow, setOverflow] = useState(false);
  useLayoutEffect(() => {
    const body = bodyRef.current;
    if (!body || expanded) return;
    const measure = () => setOverflow(body.scrollHeight > body.clientHeight + 1);
    measure();
    if (typeof ResizeObserver === "undefined") {
      window.addEventListener("resize", measure);
      return () => window.removeEventListener("resize", measure);
    }
    const observer = new ResizeObserver(measure);
    observer.observe(body);
    return () => observer.disconnect();
  }, [expanded, text]);

  return (
    <>
      <div id={id} ref={bodyRef} className="extreme-inline-message-text" data-collapsed={!expanded}>{children ?? text}</div>
      {(expanded || overflow || text.split(/\r\n|\r|\n/).length > 5) && (
        <button className="extreme-inline-message-toggle" type="button" aria-expanded={expanded} aria-controls={id}
          onClick={() => setExpanded((current) => !current)}>{t(expanded ? "收起全文" : "展开全文")}</button>
      )}
    </>
  );
}
