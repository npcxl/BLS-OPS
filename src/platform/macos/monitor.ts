import { useMonitorStore } from "@/stores/monitor-store";
import { useSessionStore } from "@/stores/session-store";
import { useExtremeStore } from "@/stores/extreme-store";
import { useTransferStore } from "@/stores/transfer-store";
import { useDomainStore } from "@/stores/domain-store";
import { native, preferences, workIndex } from "./bridge";

const previous = new Map<string, string>();
export function updateMonitor(zh: boolean) {
  const text = (en: string, cn: string) => (zh ? cn : en);
  const none = text("No data", "暂无数据");
  const entries = Object.values(useMonitorStore.getState().entries);
  const servers = useDomainStore.getState().servers;
  const work = useExtremeStore.getState();
  const groups = new Map<string, { name: string; phase: string; ids: Set<string> }>();
  function add(id: string, server: string | undefined, title: string, phase: string) {
    const key = server || id;
    const group = groups.get(key) ?? {
      name: servers.find((s) => s.id === server)?.name || title,
      phase,
      ids: new Set<string>(),
    };
    if (phase === "connected" || group.phase !== "connected") group.phase = phase;
    group.ids.add(id);
    groups.set(key, group);
  }
  const sessions = useSessionStore.getState().sessions;
  for (const s of Object.values(sessions)) add(s.sessionId, s.serverId, s.title, s.status);
  // A saved workspace association alone is not evidence of a live SSH session.
  for (const e of entries) {
    if (sessions[e.sessionId] || !e.serverId) continue;
    add(e.sessionId, e.serverId, e.serverId, e.phase);
  }
  const connected = [...groups.values()].filter((g) => g.phase === "connected").length;
  const rows = [text("Connected servers", "已连接服务器") + "  " + connected];
  const now = Date.now();
  const percent = (v?: number) => (v != null && Number.isFinite(v) ? Math.round(v) + "%" : none);
  for (const g of groups.values()) {
    const e = entries
      .filter(
        (e) =>
          g.ids.has(e.sessionId) && !(sessions[e.sessionId] && sessions[e.sessionId].status !== "connected"),
      )
      .sort((a, b) => (b.lastUpdatedAt ?? 0) - (a.lastUpdatedAt ?? 0))[0];
    const state = g.phase !== "connected" ? g.phase : e?.paused ? "paused" : (e?.phase ?? "connected");
    const labels: Record<string, string> = {
      connected: "已连接",
      closed: "已断开",
      error: "异常",
      connecting: "连接中",
      paused: "已暂停",
      unsupported: "不支持",
      idle: "空闲",
    };
    const stale = e?.lastUpdatedAt && now - e.lastUpdatedAt > Math.max(15000, 3 * e.intervalMs);
    rows.push(
      g.name +
        "  ·  " +
        (zh ? (labels[state] ?? state) : state) +
        (stale ? text(" · stale", " · 已过期") : ""),
    );
    const s = e?.snapshot;
    if (!s?.supported || state !== "connected" || stale) {
      rows.push("    " + none);
      continue;
    }
    const disk = s.disks.find((d) => d.mount_point === "/") ?? s.disks[0];
    const net = s.network.filter((n) => n.interface !== "lo");
    const speed = (key: "receive_speed" | "transmit_speed") =>
      Math.round(net.reduce((sum, n) => sum + n[key], 0) / 1024);
    rows.push(
      "    CPU " +
        percent(s.cpu.usage_percent) +
        text("   Memory ", "   内存 ") +
        percent(s.memory.usage_percent) +
        text("   Disk ", "   磁盘 ") +
        percent(disk?.usage_percent),
    );
    rows.push(
      text("    Network  ", "    网络  ") +
        (net.length ? "↓ " + speed("receive_speed") + "   ↑ " + speed("transmit_speed") + " KiB/s" : none),
    );
  }
  const tasks = Object.values(work.tasks).sort((a, b) => b.updatedAt - a.updatedAt);
  const running = tasks.filter((t) => ["running", "inspecting", "verifying"].includes(t.status));
  const failed = tasks.filter((t) => t.status === "failed");
  const waiting = tasks.filter((t) => ["waiting", "confirming"].includes(t.status));
  rows.push(
    text("Active tasks", "执行中的任务") + "  " + running.length,
    ...running.slice(0, 6).map((t) => "    " + t.title.slice(0, 65)),
  );
  rows.push(
    text("Automations", "自动化任务") + "  " + (workIndex.jobs.length || none),
    ...workIndex.jobs.slice(0, 6).map((j) => "    " + j.title.slice(0, 50) + " · " + j.status),
  );
  rows.push(text("Security alerts", "安全告警") + "  " + (workIndex.incidents ?? none));
  rows.push(
    text("Recent failures", "最近失败") + "  " + (failed.length || "0"),
    ...failed.slice(0, 3).map((t) => "    " + t.title.slice(0, 65)),
  );
  for (const task of tasks) {
    const old = previous.get(task.id);
    if (
      preferences.notify &&
      old &&
      old !== task.status &&
      !document.hasFocus() &&
      ["done", "failed", "waiting"].includes(task.status)
    ) {
      void native("notify", {
        body:
          task.status === "failed"
            ? text("Task failed", "任务失败")
            : task.status === "done"
              ? text("Task finished", "任务已完成")
              : text("Approval needed", "任务等待确认"),
      });
    }
    previous.set(task.id, task.status);
  }
  for (const id of previous.keys()) if (!work.tasks[id]) previous.delete(id);
  const uploads = Object.values(useTransferStore.getState().tasks).filter(
    (t) => t.kind === "upload" && t.state === "running" && t.size_known,
  );
  const size = uploads.reduce((n, u) => n + u.total, 0);
  const badge = waiting.length + Object.values(work.unread).filter(Boolean).length;
  return native("monitor", {
    rows,
    time: now / 1000,
    badge: badge ? String(badge) : "",
    progress: size ? uploads.reduce((n, u) => n + u.transferred, 0) / size : -1,
  });
}
