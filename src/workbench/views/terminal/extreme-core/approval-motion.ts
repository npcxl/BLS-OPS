// A fast tool event can remove the card before the approval IPC returns.
// Capture geometry before sending and animate a non-interactive copy only on acknowledgement.
export function prepareApprovalMotion(key: string, allow: boolean) {
  if (typeof document === "undefined" || typeof HTMLElement.prototype.animate !== "function" ||
    window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches) return;
  const card = Array.from(document.querySelectorAll<HTMLElement>("[data-approval-key]"))
    .find(node => node.dataset.approvalKey === key);
  const surface = card?.firstElementChild;
  const root = card?.closest<HTMLElement>(".extreme-core");
  if (!root || root.dataset.motion === "reduced" || !(surface instanceof HTMLElement) ||
    typeof surface.animate !== "function" || document.hidden) return;
  const rect = surface.getBoundingClientRect();
  if (!rect.width || !rect.height || rect.bottom <= 0 || rect.top >= window.innerHeight) return;
  const group = card?.closest(".extreme-core-step-group");
  const icon = group?.querySelector(".extreme-core-step-group-head .extreme-core-step-icon");
  const destination = icon?.getBoundingClientRect();
  const x = destination ? destination.left + destination.width / 2 : rect.left + 24;
  const y = destination ? destination.top + destination.height / 2 : rect.top;
  const dx = x - (rect.left + rect.width / 2);
  const dy = y - (rect.top + rect.height / 2);
  const started = performance.now();
  const ghost = surface.cloneNode(true) as HTMLElement;
  ghost.inert = true;
  ghost.setAttribute("aria-hidden", "true");
  for (const node of ghost.querySelectorAll("[id],[data-testid]")) {
    node.removeAttribute("id");
    node.removeAttribute("data-testid");
  }
  Object.assign(ghost.style, {
    position: "fixed", left: rect.left + "px", top: rect.top + "px",
    width: rect.width + "px", height: rect.height + "px", margin: "0",
    zIndex: "35", pointerEvents: "none", transformOrigin: "center", overflow: "hidden",
    borderColor: allow ? "rgb(var(--success))" : "rgb(var(--danger))",
  });
  const frames: Keyframe[] = allow ? [
    { transform: "translate(0,0) scale(1)", opacity: 1, easing: "ease-out" },
    { transform: "translateY(5px) scale(1.015)", offset: .18, easing: "cubic-bezier(.46,0,.8,.44)" },
    { transform: `translate(${dx * .7}px,${dy * .88}px) scale(.34)`, offset: .7, opacity: .89, easing: "ease-in" },
    { transform: `translate(${dx}px,${dy}px) scale(.035)`, opacity: 0 },
  ] : [
    { transform: "translateX(0)", opacity: 1 },
    { transform: "translateX(-5px)", offset: .15 },
    { transform: "translateX(4px)", offset: .29 },
    { transform: "translateX(0)", offset: .43, opacity: .95, easing: "ease-in" },
    { transform: "translateY(14px) scale(.96)", opacity: 0 },
  ];
  return () => {
    if (!root.isConnected || document.hidden || root.dataset.motion === "reduced" ||
      (performance.now() - started > 1500 && !surface.isConnected)) return;
    const remove = () => ghost.remove();
    try {
      root.appendChild(ghost);
      const animation = ghost.animate(frames, { duration: allow ? 385 : 310, fill: "both" });
      animation.finished.then(remove, remove);
    } catch {
      remove();
    }
  };
}
