import { native } from "./bridge";
import { hasOpenOverlay } from "@/components/ui/overlay";

// IDs are shared with the two existing primary navigation tables. No SF asset is bundled.
const symbols: Record<string, [string, string]> = {
  home: ["house", "house"],
  memory: ["book.closed", "book"],
  settings: ["gearshape", "gear"],
  permissions: ["lock.shield", "lock"],
  mcp: ["powerplug", "link"],
  ssh: ["terminal", "chevron.left.slash.chevron.right"],
  services: ["server.rack", "network"],
  logs: ["doc.text", "doc"],
  database: ["cylinder", "externaldrive"],
  projects: ["folder", "folder"],
  ai: ["bubble.left.and.bubble.right", "bubble.left"],
  tasks: ["checklist", "list.bullet"],
  deploy: ["shippingbox", "arrow.up"],
  expand: ["chevron.right", "chevron.right"],
  collapse: ["sidebar.left", "chevron.left"],
};

export function watchLayout() {
  const root = document.documentElement;
  let frame = 0,
    last = "",
    lastBoxes = "",
    version = 0,
    active = true;
  const observed = new Set<Element>();
  const schedule = () => {
    if (!frame && active) frame = requestAnimationFrame(measure);
  };
  const resize = new ResizeObserver(schedule);
  function measure() {
    frame = 0;
    const seen = new Set<Element>();
    const visible = (selector: string) =>
      Array.from(document.querySelectorAll<HTMLElement>(selector)).find(
        (node) => node.offsetWidth && getComputedStyle(node).visibility === "visible",
      );
    const rail = visible("nav[data-mac-rail]");
    const buttons = Array.from(rail?.querySelectorAll<HTMLButtonElement>("button[data-mac-item]") ?? []);
    const blocked = hasOpenOverlay() || !!visible('[role="dialog"][aria-modal="true"]');
    const items = blocked
      ? []
      : buttons.flatMap((button) => {
          const id = button.dataset.macItem!;
          const names = symbols[id];
          if (!names) return [];
          const box = button.getBoundingClientRect();
          const x = box.left + box.width / 2,
            y = box.top + box.height / 2;
          if (!button.contains(document.elementFromPoint(x, y))) return [];
          return [
            {
              symbol: names[0],
              fallback: names[1],
              x,
              y,
              active: button.hasAttribute("aria-current"),
              hover: button.matches(":hover"),
              pressed: button.matches(":active"),
              label: button.ariaLabel ?? "",
            },
          ];
        });
    const complete = items.length === buttons.length && items.length > 0;
    const key = JSON.stringify([items, complete, root.dataset.macGlass]);
    if (key !== last) {
      last = key;
      const current = ++version;
      if (!complete) delete root.dataset.macRail;
      void native("rail", { items: complete ? items : [] }).then((ok) => {
        if (current === version && active) root.dataset.macRail = ok && complete ? "on" : "off";
      });
    }
    const frames: Record<string, number[]> = {};
    for (const [id, selector] of Object.entries({
      navigation: "nav[data-mac-rail]",
      tasks: ".extreme-core-task-rail, nav[data-mac-rail] + aside",
      tools: "[data-extreme-right-pane]",
      composer: "[data-extreme-composer]",
    })) {
      const node = visible(selector);
      if (!node) continue;
      seen.add(node);
      const rect = node.getBoundingClientRect();
      frames[id] = [rect.left, rect.top, rect.width, rect.height];
    }
    for (const node of observed)
      if (!seen.has(node)) {
        resize.unobserve(node);
        observed.delete(node);
      }
    for (const node of seen)
      if (!observed.has(node)) {
        resize.observe(node);
        observed.add(node);
      }
    const boxes = JSON.stringify(frames);
    if (boxes !== lastBoxes) {
      lastBoxes = boxes;
      void native("frames", { frames });
    }
  }
  const observer = new MutationObserver((changes) => {
    if (
      changes.some(
        (c) =>
          c.type === "attributes" ||
          c.target === document.body ||
          Array.from(c.addedNodes)
            .concat(Array.from(c.removedNodes))
            .some((n) => n instanceof Element && !n.matches("svg, path, g, span, p")),
      )
    )
      schedule();
  });
  observer.observe(document.body, {
    subtree: true,
    childList: true,
    attributes: true,
    attributeFilter: [
      "aria-current",
      "aria-expanded",
      "hidden",
      "data-collapsed",
      "data-mac-item",
      "data-pane-view",
    ],
  });
  const navigate = (event: KeyboardEvent) => {
    if (
      event.isComposing ||
      event.altKey ||
      event.ctrlKey ||
      event.metaKey ||
      event.shiftKey ||
      !(event.target instanceof HTMLButtonElement) ||
      !event.target.matches("[data-mac-item]")
    )
      return;
    const rail = event.target.closest("nav");
    if (!rail) return;
    const items = [...rail.querySelectorAll<HTMLButtonElement>("button[data-mac-item]:enabled")];
    const index = items.indexOf(event.target);
    const next = {
      ArrowDown: (index + 1) % items.length,
      ArrowUp: (index + items.length - 1) % items.length,
      Home: 0,
      End: items.length - 1,
    }[event.key];
    if (next !== undefined) {
      event.preventDefault();
      items[next]?.focus();
    }
  };
  window.addEventListener("keydown", navigate);
  const events = [
    "resize",
    "pointerdown",
    "pointerup",
    "pointerover",
    "pointerout",
    "transitionend",
    "ops-appearance",
  ];
  const handle = (event: Event) => {
    if (
      !event.type.startsWith("pointer") ||
      (event.target instanceof Element && event.target.closest("[data-mac-rail]")) ||
      event.type === "pointerup"
    )
      schedule();
  };
  events.forEach((e) => window.addEventListener(e, handle, true));
  schedule();
  return () => {
    window.removeEventListener("keydown", navigate);
    active = false;
    cancelAnimationFrame(frame);
    observer.disconnect();
    resize.disconnect();
    events.forEach((e) => window.removeEventListener(e, handle, true));
    delete root.dataset.macRail;
    void native("rail", { items: [] });
  };
}
