import {
  Activity, AlertTriangle, Ban, Bell, CheckCircle2, Cloud, Database, FileCode2, FileText,
  Globe, History, Inbox, KeyRound, MessageSquare, Network, Phone, ScrollText, Send,
  Server, Settings, ShieldAlert, ShieldCheck, Sparkles, Users, WifiOff, Workflow, XCircle,
} from "@/components/icons";
import { VscodeIcon } from "../FileKindIcon";

// Keep the workbench's outline glyphs. Only product logos have their own fills.
const lines = {
  auth: [KeyRound, "text-violet-500"],
  access: [Globe, "text-sky-500"],
  firewall: [Ban, "text-orange-500"],
  service: [AlertTriangle, "text-amber-500"],
  audit: [ScrollText, "text-indigo-500"],
  waf: [ShieldCheck, "text-teal-500"],
  lua: [FileCode2, "text-indigo-500"],
  network: [Activity, "text-rose-500"],
  intrusion: [ShieldAlert, "text-red-500"],
  nodes: [Network, "text-blue-500"],
  systemd: [Settings, "text-slate-500"],
  smtp: [Inbox, "text-sky-500"],
  dingtalk: [Send, "text-blue-500"],
  wecom: [MessageSquare, "text-emerald-500"],
  webhook: [Workflow, "text-violet-500"],
  sms: [MessageSquare, "text-cyan-500"],
  twilio: [Phone, "text-rose-500"],
  watch: [ShieldCheck, "text-teal-500"],
  events: [ShieldAlert, "text-orange-500"],
  notifications: [Bell, "text-amber-500"],
  history: [History, "text-blue-500"],
  server: [Server, "text-sky-500"],
  database: [Database, "text-indigo-500"],
  cloud: [Cloud, "text-cyan-500"],
  analysis: [Sparkles, "text-violet-500"],
  evidence: [FileText, "text-blue-500"],
  disconnected: [WifiOff, "text-slate-500"],
  success: [CheckCircle2, "text-success"],
  error: [XCircle, "text-danger"],
  account: [Users, "text-indigo-500"],
} as const;

type Visual = keyof typeof lines | "docker" | "nginx" | "kubernetes";

function visual(kind: string): Visual {
  if (kind === "docker" || /^container_/.test(kind)) return "docker";
  if (kind === "nginx" || /^nginx_/.test(kind)) return "nginx";
  if (kind === "kubernetes" || /^pod_/.test(kind)) return "kubernetes";
  if (Object.prototype.hasOwnProperty.call(lines, kind)) return kind as keyof typeof lines;
  if (/^node_/.test(kind)) return "nodes";
  if (/^systemd_/.test(kind)) return "systemd";
  if (/flood|port_scan|rate_limit|too_many/.test(kind)) return "network";
  if (/^waf_|^sqli_/.test(kind)) return "waf";
  if (kind === "account_change") return "account";
  if (kind === "ssh_after_failures") return "intrusion";
  if (/^ssh_/.test(kind)) return "auth";
  if (kind === "collection_disconnected") return "disconnected";
  if (/^collection_/.test(kind)) return "evidence";
  if (kind === "server_error") return "error";
  if (kind === "access_denied" || kind === "authentication_required") return "firewall";
  return "service";
}

export function SecurityIcon({ kind, small, size = small ? 18 : 26 }: {
  kind: string; small?: boolean; size?: number;
}) {
  const key = visual(kind);
  const frame = "inline-flex shrink-0 items-center justify-center align-middle";
  if (key === "docker" || key === "nginx" || key === "kubernetes") {
    return <span aria-hidden="true" data-security-icon={key} className={frame}>
      <VscodeIcon iconKey={key} size={size} />
    </span>;
  }
  const [Icon, color] = lines[key];
  return <span aria-hidden="true" data-security-icon={key} className={frame + " " + color}>
    <Icon size={size} strokeWidth={size > 20 ? 1.75 : 2} />
  </span>;
}
