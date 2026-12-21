import { Channel, invoke } from "@tauri-apps/api/core";

export type LogKind = "lua" | "access" | "auth" | "service" | "waf" | "firewall" | "audit" | "nginx" | "docker" | "kubernetes" | "nodes" | "systemd";
export interface WatchRequest {
  serverId: string;
  source: LogKind;
  path: string;
  threshold: number;
  ai: boolean;
  mail: number;
  channels?: string[];
  createOnly?: boolean;
}

export interface DatabaseMetric {
  key: string; title: string; group: string; unit: string; limit: number | null;
}
export interface DatabasePoint {
  at: number;
  values: Record<string, number>;
  reasons?: Record<string, string>;
  clients?: { ip: string; count: number }[];
  unresolved?: number;
  hot?: { id: string; calls: number; rate: number }[];
}
export interface DatabaseTarget {
  profileId: string; name: string; engine: string; endpoint: string; binding: string | null; metrics: DatabaseMetric[];
}
export interface DatabaseWatchRequest {
  profileId: string; binding: string; rules: Record<string, number | null>;
  watchId?: string; revision?: string; ai: boolean; channels: string[];
}
export interface DatabaseHistory extends Omit<DatabaseTarget, "endpoint" | "binding"> {
  binding: string; history: DatabasePoint[];
}

export interface Watch extends Omit<WatchRequest, "ai" | "source"> {
  source: LogKind | "database";
  database?: DatabaseHistory | null;
  revision?: string;
  id: string;
  enabled: number;
  ai: number;
  lastRead: number;
  lastLogAt?: number | null;
  lastAttempt?: number;
  collecting?: boolean;
  lastEvent: number;
  issue: string;
  checked?: number | null;
  faults?: number | null;
  wafReady?: number | null;
}

export interface Incident {
  id: string;
  serverId: string;
  watchId: string;
  signal: string;
  ip: string;
  basis: string;
  site: string;
  route: string;
  severity: number;
  status: "open" | "ack" | "closed" | "false_positive" | "recovered";
  count: number;
  firstSeen: number;
  lastSeen: number;
  mutedUntil: number;
  evidence: { at: number; slot: number; total: number; reference: string }[];
  assessment: string;
  aiState: string;
  baseline: number;
  delivery: string;
}

export interface MailSettings { host: string; sender: string; recipient: string; includeIp?: boolean }

export interface SecuritySnapshot {
  watches: Watch[];
  incidents: Incident[];
  history: { serverId: string; time: number; action: string; detail: string }[];
  mail: MailSettings | null;
  model: string | null;
  channels?: NotifyChannel[];
}
export type NotifyKind = "smtp" | "dingtalk" | "wecom" | "webhook" | "sms" | "twilio";
export interface NotifyChannel { id: string; name: string; kind: NotifyKind; enabled: number }
export interface ChannelSettings { kind: NotifyKind; name: string; endpoint: string; secret: string; sender: string; recipient: string }
export interface Delivery { event: string; channel: string; phase: string; status: string; attempts: number; time: number; reason: string }
export const notifications = {
  list: () => invoke<{ channels: NotifyChannel[]; entries: Delivery[] }>("notification_channels"),
  create: (input: ChannelSettings) => invoke<void>("notification_create", { input }),
  action: (id: string, action: "enable" | "disable" | "test" | "remove") => invoke<void>("notification_action", { id, action }),
};

export interface LogAccessPlan {
  sessionId: string; token: string; user: string; action: "create" | "owner" | "acl"; matched: boolean;
}

export interface LogPaths {
  sessionId?: string;
  paths: string[];
  issues: Record<string, "missing" | "denied" | "not_file" | "unsafe" | "unavailable">;
}

export interface CollectorPreview {
  sessionId: string;
  paths: string[];
  installed: boolean;
  mode: "logs" | "openresty";
  sites: string[];
  site?: string;
  config: string;
  changes: string[];
  token: string;
  note: string;
}
export interface ScanResult {
  checked?: number | null;
  events: [string, string, string, string, string, string, number, number][];
  invalid: number;
  gap: string;
}
async function runDatabaseWatch<T>(input: DatabaseWatchRequest, once: boolean, progress?: (n: number) => void) {
  let active = true;
  const onAttempt = new Channel<number>(n => { if (active) progress?.(n); });
  try {
    return await invoke<T>("security_database_watch", { input, once, onAttempt });
  } finally {
    active = false;
  }
}

export const securityApi = {
  databaseTargets: () => invoke<DatabaseTarget[]>("security_database_targets"),
  inspectDatabase: (input: DatabaseWatchRequest, progress?: (n: number) => void) => runDatabaseWatch<DatabasePoint>(input, true, progress),
  watchDatabase: (input: DatabaseWatchRequest, progress?: (n: number) => void) => runDatabaseWatch<{ id: string }>(input, false, progress),
  snapshot: () => invoke<SecuritySnapshot>("security_snapshot"),
  planLogAccess: (serverId: string, source: LogKind, path: string) =>
    invoke<LogAccessPlan>("security_log_access", { serverId, source, path, approval: null }),
  repairLogAccess: (serverId: string, source: LogKind, path: string, approval: {
    sessionId: string; token: string; confirmed: boolean; mode: string; protectedPaths: string[];
  }) => invoke<{ done: true }>("security_log_access", { serverId, source, path, approval }),
  logPaths: (serverId: string) => invoke<LogPaths>("security_probe", { serverId, site: "", logsOnly: true }),
  probe: (serverId: string, site = "") => invoke<CollectorPreview>("security_probe", { serverId, site }),
  apply: (approval: {
    serverId: string; sessionId: string; mode: string; protectedPaths: string[];
    site: string; token: string; undo: boolean; confirmed: boolean;
  }) => invoke<{ installed: boolean; site: string }>("security_apply", { approval }),
  inspect: (input: WatchRequest) => invoke<ScanResult>("security_watch", { input, once: true }),
  watch: (input: WatchRequest) => invoke<{ id: string }>("security_watch", { input, once: false }),
  exportNode: (input: WatchRequest) => invoke<string>("security_export_node", { input }),
  action: (id: string, action: string) => invoke<void>("security_action", { id, action }),
  retryWatch: (id: string, revision: string) => invoke<void>("security_action", { id, revision, action: "retry" }),
  previewMail: (incidentId?: string) =>
    invoke<{ subject: string; html: string }>("security_mail_preview", { incidentId: incidentId ?? null }),
  mail: (action: "save" | "test" | "remove", settings?: MailSettings, password?: string) =>
    invoke<void>("security_mail", { action, settings: settings ?? null, password: password ?? null }),
};
