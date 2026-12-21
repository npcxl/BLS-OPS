/** React Bits Rewrite Diff · https://reactbits.dev/micro/rewrite-diff · LICENSE.txt */
import { useState, useRef, useMemo, useLayoutEffect } from "react";
import { useTranslation } from "react-i18next";
import { compareRewrite, type RewriteReview } from "./rewrite-diff";
import { motion, useReducedMotion } from 'motion/react';
import { HugeiconsIcon } from '@hugeicons/react';
import {
  Undo02Icon,
  Tick02Icon,
  Cancel01Icon,
  QuillWrite01Icon,
  ArrowLeft01Icon,
  ArrowRight01Icon
} from '@hugeicons/core-free-icons';
import './RewriteDiff.css';

interface RewriteDiffProps {
  title: string;
  original: string;
  review: RewriteReview;
  onChange: (text: string, review: RewriteReview) => void;
  reducedMotion?: boolean;
}

// Decisions belong to the caller's draft. Moving between chat and the editor
// must never turn reviewing text into an instruction to save or run a task.
export default function RewriteDiff({ title, original, review, onChange, reducedMotion }: RewriteDiffProps) {
  const { t } = useTranslation();
  const { suggestion, history } = review;
  const { parts, count } = useMemo(() => compareRewrite(original, suggestion), [original, suggestion]);
  const [selected, move] = useState(0);
  const decisions = new Map(history.map(edit => [edit.id, edit.accept]));
  const pending = Array.from({ length: count }, (_, i) => i).filter(i => !decisions.has(i));
  const active = pending.includes(selected) ? selected : pending[0];
  const index = pending.indexOf(active);
  const complete = pending.length === 0;
  const systemReduced = useReducedMotion();
  const reduced = systemReduced || reducedMotion || Math.max(original.length, suggestion.length) > 900;
  const time = reduced ? 0 : 0.24;
  const spring = time ? { type: 'spring' as const, duration: time, bounce: 0.09 } : { duration: 0 };
  const fade = { duration: time * 0.55 };
  const undo = useRef<HTMLButtonElement>(null);
  const accept = useRef<HTMLButtonElement>(null);
  const focus = useRef(false);
  useLayoutEffect(() => {
    if (!focus.current) return;
    focus.current = false;
    (complete ? undo : accept).current?.focus({ preventScroll: true });
  }, [complete, history]);

  const textBox = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const box = textBox.current;
    const item = box?.querySelector<HTMLElement>('[aria-pressed="true"]');
    if (!box || !item || box.scrollHeight <= box.clientHeight) return;
    const top = item.getBoundingClientRect().top - box.getBoundingClientRect().top;
    if (top < 0 || top + item.offsetHeight > box.clientHeight) box.scrollTop += top - 12;
  }, [active, history]);

  const step = (dir: number) => move(pending[(index + dir + pending.length) % pending.length]);
  const commit = (next: RewriteReview["history"], id: number) => {
    // The proposed draft is already editable. Reject only the selected
    // change, keeping other suggestions available to edit or review.
    const rejected = new Set(next.filter(edit => !edit.accept).map(edit => edit.id));
    const text = parts.map(part => (rejected.has(part.id) ? part.before : part.after)).join("");
    focus.current = next.length === count || next.length === 0 || complete;
    move(id);
    onChange(text, { suggestion, history: next, complete: next.length === count });
  };
  const decide = (accept: boolean) => {
    if (complete) return;
    commit([...history, { id: active, accept }], pending[index + 1] ?? pending[0]);
  };
  const revert = () => {
    const last = history[history.length - 1];
    if (last) commit(history.slice(0, -1), last.id);
  };
  const icon = (glyph: typeof Tick02Icon, size = 17) => (
    <HugeiconsIcon icon={glyph} size={size} strokeWidth={1.85} aria-hidden="true" />
  );
  return (
    <div
      className="rewrite-diff"
      data-reduced={reduced || undefined}
      role="group"
      aria-label={title}
      onKeyDown={e => {
        if (!complete && pending.length > 1 && (e.key === 'ArrowRight' || e.key === 'ArrowLeft')) {
          e.preventDefault();
          step(e.key === 'ArrowRight' ? 1 : -1);
        }
      }}
    >
      <div className="rewrite-diff__header">
        <span className="rewrite-diff__heading" role="status">
          {icon(complete ? Tick02Icon : QuillWrite01Icon, 18)}{' '}
          {title}
          {complete && <span className="rewrite-diff__done">{t(count ? "已核对" : "无变化")}</span>}
        </span>
        {!complete && (
          <div className="rewrite-diff__pager">
            <button
              type="button"
              className="rewrite-diff__tap rewrite-diff__nav"
              disabled={pending.length < 2}
              aria-label={t("上一处改动")}
              onClick={() => step(-1)}
            >
              {icon(ArrowLeft01Icon, 15)}
            </button>
            <span className="rewrite-diff__position" aria-live="polite">
              {index + 1} / {pending.length}
            </span>
            <button
              type="button"
              className="rewrite-diff__tap rewrite-diff__nav"
              disabled={pending.length < 2}
              aria-label={t("下一处改动")}
              onClick={() => step(1)}
            >
              {icon(ArrowRight01Icon, 15)}
            </button>
          </div>
        )}
        {complete && count > 0 && (
          <button
            type="button"
            className="rewrite-diff__tap rewrite-diff__undo"
            ref={undo}
            onClick={revert}
          >
            {icon(Undo02Icon, 16)} {t("撤销")}
          </button>
        )}
      </div>
      <div ref={textBox} className="rewrite-diff__text">
        {parts.map(({ before, after, id }, i) => {
          if (id === -1) {
            if (reduced) return before;
            return before.split(/(\s+)/).map((word, w) =>
              word.trim() ? (
                <motion.span key={`${i}:${w}`} layout="position" transition={spring} className="rewrite-diff__word">
                  {word}
                </motion.span>
              ) : (
                word
              )
            );
          }
          const chosen = decisions.get(id);
          if (chosen !== undefined) {
            const value = chosen ? after : before;
            return (
              <motion.span
                key={i}
                className="rewrite-diff__word"
                layout={reduced ? false : 'position'}
                initial={reduced ? false : { opacity: 0.3, y: chosen ? 3 : -3, filter: 'blur(3px)' }}
                animate={{ opacity: 1, y: 0, filter: 'blur(0px)' }}
                transition={{ ...spring, opacity: fade }}
              >
                {value}
              </motion.span>
            );
          }
          const del = before.trim(),
            ins = after.trim();
          return (
            <motion.button
              type="button"
              key={i}
              layout={reduced ? false : 'position'}
              className="rewrite-diff__change"
              data-edit={id}
              aria-pressed={id === active}
              aria-label={
                del && ins
                  ? t("将“{{before}}”替换为“{{after}}”", { before: del, after: ins })
                  : del
                    ? t("删除“{{text}}”", { text: del })
                    : ins
                      ? t("插入“{{text}}”", { text: ins })
                      : t("调整空白字符")
              }
              onClick={() => move(id)}
              onFocus={() => move(id)}
              initial={false}
              animate={{ opacity: id === active ? 1 : 0.84 }}
              transition={{ ...spring, opacity: fade }}
            >
              {(del || (!del && before)) && (
                <span className="rewrite-diff__removed">
                  {del || '␣'}
                </span>
              )}
              {before && after ? ' ' : null}
              {(ins || (!ins && after)) && <span className="rewrite-diff__inserted">{ins || '␣'}</span>}
            </motion.button>
          );
        })}
      </div>
      <motion.div
        inert={complete}
        aria-hidden={complete}
        className="rewrite-diff__clip"
        initial={false}
        animate={{ height: complete ? 0 : 'auto', opacity: complete ? 0 : 1 }}
        transition={{ ...spring, opacity: fade }}
      >
        <div className="rewrite-diff__actions">
          <button
            type="button"
            className="rewrite-diff__tap rewrite-diff__undo"
            disabled={complete || !history.length}
            onClick={revert}
          >
            {icon(Undo02Icon, 16)} {t("撤销")}
          </button>
          <button type="button" className="rewrite-diff__tap rewrite-diff__reject" disabled={complete} onClick={() => decide(false)}>
            {icon(Cancel01Icon, 15)}{t("拒绝改动")}
          </button>
          <button
            type="button"
            ref={accept}
            disabled={complete}
            className="rewrite-diff__tap rewrite-diff__accept"
            onClick={() => decide(true)}
          >
            {icon(Tick02Icon, 17)}{t("接受改动")}
          </button>
        </div>
      </motion.div>
    </div>
  );
}
