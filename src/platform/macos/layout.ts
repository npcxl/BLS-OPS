import { syncSegments } from "./segments";
import { native } from "./bridge";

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
  expand: ["sidebar.left", "chevron.right"],
  collapse: ["sidebar.left", "chevron.left"],
};

export function watchLayout(onWorkSidebar?: (available: boolean) => void) {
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
  let hovered: Element | null = null;
  let pressed: Element | null = null;
  const resize = new ResizeObserver(() => {
    if (!active) return;
    // ResizeObserver already runs after layout. Avoid an extra frame while dragging.
    cancelAnimationFrame(frame);
    measure();
  });
  function measure() {
    frame = 0;
    syncSegments();
    const seen = new Set<Element>();
    const visible = (selector: string) =>
      Array.from(document.querySelectorAll<HTMLElement>(selector)).find(
        (node) => node.offsetWidth && getComputedStyle(node).visibility === "visible",
      );
    const rail = visible("nav[data-mac-rail]");
    const buttons = Array.from(rail?.querySelectorAll<HTMLButtonElement>("button[data-mac-item]") ?? []);
    onWorkSidebar?.(
      Boolean(rail?.closest(".extreme-core") && buttons.some((b) => b.hasAttribute("aria-expanded"))),
    );
    const items = buttons.flatMap((button) => {
      const id = button.dataset.macItem!;
      const names = symbols[id];
      if (!names) return [];
      const box = button.getBoundingClientRect();
      const x = box.left + box.width / 2,
        y = box.top + box.height / 2;
      // Only the surface over this button matters. Keep SF Symbols behind
      // modal scrims and let the WebView paint any overlapping popup.
      const hit = document.elementFromPoint(x, y);
      const covered = !button.contains(hit);
      const dimmed = covered && !!hit?.querySelector(':scope > [role="dialog"][aria-modal="true"]');
      return [
        {
          symbol: names[0],
          fallback: names[1],
          x,
          y,
          active: button.hasAttribute("aria-current"),
          dimmed,
          obscured: covered && !dimmed,
          hover: !covered && button === hovered,
          pressed: !covered && button === pressed,
          label: button.ariaLabel ?? "",
        },
      ];
    });
    const complete = items.length === buttons.length && items.length > 0;
    const key = JSON.stringify([items, complete, root.dataset.macGlass, root.dataset.windowFocused, root.style.getPropertyValue("--mac-accent")]);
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
      tools: '[data-extreme-right-pane][data-pane-view="split"]:not([data-pane-overlay])',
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
  // Observe direct children along the shell paths. Message bodies, terminal
  // output and file rows are siblings below these boundaries, never subtrees.
  const observer = new MutationObserver((changes) => {
    if (changes.some((c) => c.type === "childList" && !(c.target as Element).closest("[data-mac-rail]")))
      bindBoundaries();
    schedule();
  });
  function bindBoundaries() {
    observer.disconnect();
    const boundaries = new Set<Element>([document.body]);
    for (const node of document.querySelectorAll(
      ".app-shell, .extreme-core, .extreme-core-content, .extreme-core-chat-content, " +
        ".extreme-core-composer-wrap, nav[data-mac-rail], [data-extreme-right-pane], .extreme-core-task-rail",
    )) {
      for (let parent = node.parentElement; parent && !boundaries.has(parent); parent = parent.parentElement)
        boundaries.add(parent);
      if (node.matches("nav[data-mac-rail]")) {
        observer.observe(node, {
          childList: true, subtree: true, attributes: true,
          attributeFilter: ["aria-current", "aria-expanded", "aria-label", "data-mac-item", "hidden"],
        });
      } else if (node.matches("[data-extreme-right-pane], .extreme-core-task-rail")) {
        observer.observe(node, {
          attributes: true, attributeFilter: ["data-pane-view", "data-pane-overlay", "data-collapsed", "hidden"],
        });
      } else boundaries.add(node);
    }
    for (const node of boundaries) {
      observer.observe(node, {
        childList: true, attributes: true,
        attributeFilter: ["aria-hidden", "hidden", "data-managing", "data-welcome", "data-extreme-appearance"],
      });
    }
  }
  bindBoundaries();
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
  const focus = (event?: Event) => {
    const focused = event?.type !== "blur" && document.hasFocus();
    if (!focused) hovered = pressed = null;
    root.dataset.windowFocused = String(focused);
    schedule();
  };
  window.addEventListener("focus", focus);
  window.addEventListener("blur", focus);
  focus();
  const events = [
    "resize",
    "pointerdown",
    "pointerup",
    "pointerleave",
    "pointercancel",
    "pointerover",
    "pointerout",
    "transitionend",
    "ops-appearance",
  ];
  const handle = (event: Event) => {
    if (
      event.type === "transitionend" &&
      !(event.target instanceof Element && event.target.matches(
        ".extreme-core-task-rail, [data-extreme-right-pane], [data-extreme-composer], [data-mac-rail]",
      ))
    ) return;
    if (event.type.startsWith("pointer")) {
      const target = event.target instanceof Element ? event.target : null;
      const button = target?.closest("[data-mac-item]") ?? null;
      const previous = hovered;
      const down = pressed;
      if (event.type === "pointerout") {
        const next = (event as PointerEvent).relatedTarget;
        hovered = next instanceof Element ? next.closest("[data-mac-item]") : null;
      } else if (event.type === "pointerleave") {
        if (!target || target.matches("html, nav[data-mac-rail], [data-mac-item]")) hovered = null;
      } else if (event.type === "pointercancel") hovered = null;
      else hovered = button;
      if (event.type === "pointerdown") pressed = button;
      if (event.type === "pointerup" || pressed !== hovered) pressed = null;
      if (previous === hovered && down === pressed) return;
    }
    schedule();
  };
  events.forEach((e) => window.addEventListener(e, handle, true));
  schedule();
  return () => {
    window.removeEventListener("keydown", navigate);
    window.removeEventListener("focus", focus);
    window.removeEventListener("blur", focus);
    delete root.dataset.windowFocused;
    active = false;
    cancelAnimationFrame(frame);
    observer.disconnect();
    resize.disconnect();
    events.forEach((e) => window.removeEventListener(e, handle, true));
    delete root.dataset.macRail;
    void native("rail", { items: [] });
  };
}
