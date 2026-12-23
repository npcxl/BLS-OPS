import type { Terminal } from "@xterm/xterm";
import type { FitAddon } from "@xterm/addon-fit";
import { onMac } from "./bridge";

const preference = "bls-ops.mac.terminal";
const changed = "ops-mac-terminal";
interface Options { family?: string; size?: number; color?: string }
function options(): Options {
  try {
    return JSON.parse(localStorage.getItem(preference) || "{}") || {};
  } catch { return {}; }
}

export function terminalPanelEvent(key: string, payload: string) {
  const next = options();
  if (key === "font") {
    const [size,...name] = payload.split(":");
    if (!Number.isFinite(Number(size)) || !name.length) return;
    next.family = name.join(":");
    next.size = Math.min(32,Math.max(9,Number(size)));
  } else if (key === "color" && /^[a-f0-9]{6}$/i.test(payload)) next.color = "#" + payload;
  else if (key !== "resetTerminal") return;
  if (key === "resetTerminal") localStorage.removeItem(preference);
  else localStorage.setItem(preference,JSON.stringify(next));
  window.dispatchEvent(new Event(changed));
}

export function terminalAppearance(host: HTMLElement, term: Terminal, fit: Pick<FitAddon,"fit">) {
  if (!onMac()) return;
  const baseFamily = term.options.fontFamily;
  let baseHighlight = term.options.theme?.selectionBackground;
  let prior: Options | undefined;
  function apply() {
    const current = options();
    if (!prior || prior.family !== current.family || prior.size !== current.size) {
      if (current.family || prior?.family) {
        term.options.fontFamily = current.family ? JSON.stringify(current.family) + ",monospace" : baseFamily;
        term.options.fontSize = current.size ?? 13;
        fit.fit();
      }
    }
    if (current.color || prior?.color)
      term.options.theme = {...term.options.theme,selectionBackground:current.color ? current.color+"55" : baseHighlight};
    prior = current;
  }
  apply();
  window.addEventListener(changed,apply);
  let start = 13;
  const begin = () => { start = term.options.fontSize ?? 13; };
  const zoom = (event: Event) => {
    const scale = (event as Event & {scale:number}).scale;
    if (!Number.isFinite(scale)) return;
    event.preventDefault();
    const size = Math.max(9,Math.min(32,Math.round(start * scale)));
    if (term.options.fontSize === size) return;
    term.options.fontSize = size;
    fit.fit();
  };
  host.addEventListener("gesturestart",begin);
  host.addEventListener("gesturechange",zoom);
  return {
    theme() { baseHighlight = term.options.theme?.selectionBackground; apply(); },
    dispose() {
      window.removeEventListener(changed,apply);
      host.removeEventListener("gesturestart",begin);
      host.removeEventListener("gesturechange",zoom);
    },
  };
}
