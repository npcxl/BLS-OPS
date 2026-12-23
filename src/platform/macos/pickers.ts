import { nativeReady, request } from "./bridge";
import { i18n } from "@/i18n";

type Button = {label: string; select: () => void};
type Row = Button & {hint?: string; keywords?: string; checked?: boolean};

function present(anchor: HTMLElement | null, data: Record<string, unknown>, actions: Map<string, () => void>) {
  if (!anchor || !nativeReady()) return false;
  const {x, y, width, height} = anchor.getBoundingClientRect();
  void request("picker", { x, y, width, height, ...data }).then(reply => {
    if (anchor.isConnected) actions.get(reply)?.();
  });
  return true;
}

function buttons(items: Button[], actions: Map<string, () => void>) {
  return items.map(({label,select},index) => {
    const id = "action:" + index;
    actions.set(id,select);
    return {label,id};
  });
}

export function pickRows(anchor: HTMLElement | null, search: string, items: Row[], extra: Button[]) {
  if (!nativeReady()) return false;
  const actions = new Map<string, () => void>();
  const rows = items.map(({label,hint,checked,keywords,select}, index) => {
    const id = String(index);
    actions.set(id,select);
    return {label,hint,checked,id,match:[label,hint,keywords].filter(Boolean).join(" ")};
  });
  return present(anchor, {
    rows, search, empty: i18n.language.startsWith("zh") ? "无匹配项" : "No matches",
    buttons: buttons(extra,actions),
  },actions);
}

export function pickUsage(anchor: HTMLElement, data: {
  lines: string[]; percent?: number; scope: string; length: string;
  modes: Row[]; budgets: Row[]; extra: Button[];
}) {
  const actions = new Map<string, () => void>();
  data.modes.forEach((row,i) => actions.set("mode:"+i,row.select));
  data.budgets.forEach((row,i) => actions.set("budget:"+i,row.select));
  return present(anchor, {
    lines:data.lines, percent:data.percent, scope:data.scope, length:data.length,
    modes:data.modes.map(row => row.label), mode:data.modes.findIndex(row => row.checked),
    budgets:data.budgets.map(row => row.label), budget:data.budgets.findIndex(row => row.checked),
    buttons:buttons(data.extra,actions),
  },actions);
}
