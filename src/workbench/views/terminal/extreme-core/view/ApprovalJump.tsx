import { useLayoutEffect, useRef, useState, type ReactNode } from "react";

/** Only keep a way back when the real approval is outside the message viewport. */
export function ApprovalJump({ approvalKey, children }: { approvalKey: string; children: ReactNode }) {
  const [visible, setVisible] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const doc = ref.current?.ownerDocument;
    if (!doc || typeof IntersectionObserver === "undefined") return;
    const target = Array.from(doc.querySelectorAll<HTMLElement>("[data-approval-key]"))
      .find(el => el.dataset.approvalKey === approvalKey);
    if (!target) return;
    const observer = new IntersectionObserver(([entry]) => {
      if (entry) setVisible(entry.isIntersecting && entry.intersectionRatio >= 0.25);
    }, { threshold: [0, 0.25] });
    observer.observe(target);
    return () => observer.disconnect();
  }, [approvalKey]);
  return <div ref={ref} className="extreme-core-approval-navigation" hidden={visible}>{visible ? null : children}</div>;
}
