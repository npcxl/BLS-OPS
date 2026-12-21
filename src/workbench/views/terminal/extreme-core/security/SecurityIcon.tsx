import {
  Activity, AlertTriangle, Ban, Bell, CheckCircle2, Cloud, Database, FileCode2, FileText,
  Globe, History, Inbox, KeyRound, MessageSquare, Network, Phone, ScrollText, Send,
  Server, Settings, ShieldAlert, ShieldCheck, Sparkles, Users, WifiOff, Workflow, XCircle,
} from "@/components/icons";
import { VscodeIcon } from "../FileKindIcon";

// Keep the workbench's outline glyphs. Only product logos have their own fills.
const lines = {
  auth: KeyRound,
  access: Globe,
  firewall: Ban,
  service: AlertTriangle,
  audit: ScrollText,
  waf: ShieldCheck,
  lua: FileCode2,
  network: Activity,
  intrusion: ShieldAlert,
  nodes: Network,
  systemd: Settings,
  smtp: Inbox,
  dingtalk: Send,
  wecom: MessageSquare,
  webhook: Workflow,
  sms: MessageSquare,
  twilio: Phone,
  watch: ShieldCheck,
  events: ShieldAlert,
  notifications: Bell,
  history: History,
  server: Server,
  database: Database,
  database_threshold: Database,
  database_collection: Database,
  cloud: Cloud,
  analysis: Sparkles,
  evidence: FileText,
  disconnected: WifiOff,
  success: CheckCircle2,
  error: XCircle,
  account: Users,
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
  const Icon = lines[key];
  return <span aria-hidden="true" data-security-icon={key} className={frame + " text-current"}>
    <Icon size={size} strokeWidth={size > 20 ? 1.75 : 2} />
  </span>;
}
