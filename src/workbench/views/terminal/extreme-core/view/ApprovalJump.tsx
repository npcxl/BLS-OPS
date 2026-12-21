import { useLayoutEffect, useRef, useState, type ReactNode } from "react";

/** Only keep a way back when the real approval is outside the message viewport. */
export function ApprovalJump({ approvalKey, children }: { approvalKey: string; children: ReactNode }) {
  const [visible, setVisible] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const column = ref.current?.closest(".extreme-core-chat-content");
    const viewport = column?.querySelector<HTMLElement>(".extreme-core-chat");
    if (!viewport || typeof IntersectionObserver === "undefined") return;
    let target: HTMLElement | undefined;
    const observer = new IntersectionObserver(entries => {
      const entry = entries.find(item => item.target === target);
      if (entry) setVisible(entry.isIntersecting && entry.intersectionRatio >= 0.9);
    }, { root: viewport, threshold: [0, 0.9] });

    const bind = () => {
      if (target && viewport.contains(target)) return;
      observer.disconnect();
      const card = Array.from(viewport.querySelectorAll<HTMLElement>("[data-approval-key]"))
        .find(el => el.dataset.approvalKey === approvalKey);
      target = card?.querySelector<HTMLElement>("[data-approval-actions]") ?? undefined;
      if (!target) {
        setVisible(false);
        return;
      }
      // Measure before paint. An expanded command may push the buttons below the fold.
      const bounds = viewport.getBoundingClientRect();
      const actions = target.getBoundingClientRect();
      const height = Math.min(bounds.bottom, actions.bottom) - Math.max(bounds.top, actions.top);
      setVisible(actions.height > 0 && height >= actions.height * 0.9);
      observer.observe(target);
    };
    bind();
    // The virtualized transcript can unmount and restore the same approval.
    const changes = new MutationObserver(bind);
    changes.observe(viewport, { childList: true, subtree: true });
    return () => {
      target = undefined;
      changes.disconnect();
      observer.disconnect();
    };
  }, [approvalKey]);
  return <div ref={ref} className="extreme-core-approval-navigation" hidden={visible}>{visible ? null : children}</div>;
}
