/**
 * 超能模式的内置运维技能 + 服务器能力探测。
 *
 * 技能本身由现有 Agent 工具提供（run_shell / read_file / …），这里只负责
 * "这台服务器有没有对应的运行时"与"默认是否勾选"。探测是一次只读 SSH
 * 往返，结果按服务器缓存；重连（sessionId 变化）时重新探测。
 */

export type BuiltinMcpId =
  | "inspect"
  | "security"
  | "logs"
  | "files"
  | "dns"
  | "docker"
  | "nginx"
  | "systemd"
  | "database"
  | "cluster"
  | "git"
  | "release"
  | "resources"
  | "timers"
  | "backups"
  | "apps"
  | "latency";

export interface McpEnvProbe {
  /** 探测会话；重连后与当前 sessionId 不一致就重探。 */
  sessionId: string;
  checkedAt: number;
  docker: boolean;
  compose: boolean;
  nginx: boolean;
  systemd: boolean;
  database: boolean;
  dns: boolean;
  files: boolean;
  logs: boolean;
  inspect: boolean;
}

export interface BuiltinMcpSkill {
  id: BuiltinMcpId;
  name: string;
  summary: string;
  detail: string;
  /** 需要哪项探测结论；没有 = 只要 SSH 连接就可用。 */
  requires?: "docker" | "nginx" | "systemd" | "database" | "dns";
  /** 默认是否勾选；缺省 = 可用即勾选。需要用户按需启用的技能这里写 false。 */
  defaultEnabled?: boolean;
  guidanceEn?: string;
}

export const BUILTIN_MCP_SKILLS: BuiltinMcpSkill[] = [
  {
    id: "inspect",
    name: "服务器巡检",
    summary: "查看系统状态、进程、端口与资源",
    detail: "通过当前 SSH 连接执行只读命令，适合先了解机器现状。",
  },
  {
    id: "security",
    name: "服务器安全巡检",
    summary: "检查暴露面、账号权限、补丁、异常登录与持久化",
    detail:
      "只读巡检：先确定范围，再按证据覆盖资产、SSH、补丁、Web/TLS、数据库、凭证、日志与备份；遇到 Docker / K8s / 云资源按实际权限扩展。",
    /*
     * 不默认勾选：巡检提示词只应在用户要安全巡检（或手动勾选）时出现，
     * 否则每条普通对话都会被加上一整段安全要求。
     */
    defaultEnabled: false,
  },
  {
    id: "logs",
    name: "实时日志",
    summary: "读取服务日志与 journal / 容器输出",
    detail: "沿用现有日志通道；连接断开时不可用。",
  },
  {
    id: "files",
    name: "远程文件",
    summary: "读取、修改、上传与解压文件",
    detail: "受任务权限与备份策略约束；只读档会拒绝写入。",
  },
  {
    id: "dns",
    name: "DNS / TLS / HTTP",
    summary: "解析域名、检查证书与 HTTP 响应",
    detail: "需要当前服务器能执行 dig / curl 等只读命令。",
    requires: "dns",
  },
  {
    id: "docker",
    name: "Docker / Compose",
    summary: "查看容器、Compose 服务与镜像",
    detail: "检测到 docker 后默认启用；未安装时不可用。",
    requires: "docker",
  },
  {
    id: "nginx",
    name: "Nginx / 站点排查",
    summary: "检查站点配置、语法与容器内 Nginx",
    detail: "检测到 nginx 或 /etc/nginx 后默认启用。",
    requires: "nginx",
  },
  {
    id: "systemd",
    name: "systemd",
    summary: "查看与操作 systemd 服务",
    detail: "检测到 systemctl 后默认启用；重启关键服务仍按严重操作确认。",
    requires: "systemd",
  },
  {
    id: "database",
    name: "数据库排查",
    summary: "连接 MySQL / PostgreSQL / Redis 排查",
    detail: "检测到 MySQL、MariaDB、PostgreSQL 或 Redis 客户端后启用。",
    requires: "database",
  },
  {
    id: "cluster",
    name: "Kubernetes",
    summary: "核对集群、工作负载与事件",
    detail: "核实当前集群与命名空间，关联工作负载、实例状态和近期事件，指出异常开始时间。",
    guidanceEn:
      "Confirm cluster and namespace, correlate workloads, instance state and recent events, and identify when anomalies began.",
    defaultEnabled: false,
  },
  {
    id: "git",
    name: "Git",
    summary: "查看版本、工作区和提交差异",
    detail: "先确认仓库、分支和未提交变更，比较指定版本并保留本地改动。",
    guidanceEn:
      "Confirm repository, branch and local changes before comparing revisions. Preserve uncommitted work.",
    defaultEnabled: false,
  },
  {
    id: "release",
    name: "构建部署",
    summary: "核实构建产物、发布目标和回滚条件",
    detail: "核实构建方式、制品和目标版本，变更前说明回退条件，发布后验证实际版本和服务健康。",
    guidanceEn:
      "Check build method, artifact and target version. Explain rollback conditions before changes and verify deployed version and health.",
    defaultEnabled: false,
  },
  {
    id: "resources",
    name: "资源分析",
    summary: "对比 CPU、内存、磁盘采样",
    detail: "对比带时间的资源样本，区分瞬时高峰与持续压力。缺少历史样本时说明观察窗口。",
    guidanceEn:
      "Compare timestamped samples and distinguish spikes from sustained load. Report the observation window.",
    defaultEnabled: false,
  },
  {
    id: "timers",
    name: "定时任务",
    summary: "查看 Cron 和系统定时器",
    detail: "核实调度来源、执行用户、时区、最近结果与下次触发时间，标注无法确认项。",
    guidanceEn: "Identify scheduler, user, time zone, most recent result and next run. Mark unknowns.",
    defaultEnabled: false,
  },
  {
    id: "backups",
    name: "备份恢复",
    summary: "核对备份、差异与恢复结果",
    detail: "核验备份和目标身份，先展示差异及恢复影响，得到明确恢复授权后再按权限执行，最后回读验证。",
    guidanceEn:
      "Verify backup and target, show differences and impact, require explicit restoration intent and verify after recovery.",
    defaultEnabled: false,
  },
  {
    id: "apps",
    name: "应用诊断",
    summary: "关联运行时、服务状态与错误日志",
    detail: "根据实际运行时关联服务、版本、启动方式与近期异常，区分已核实原因和待验证推断。",
    guidanceEn:
      "Correlate runtime, service, version, startup and errors. Separate verified causes from hypotheses.",
    defaultEnabled: false,
  },
  {
    id: "latency",
    name: "性能分析",
    summary: "分析延迟、慢查询和资源瓶颈",
    detail: "对齐同一时间窗口的耗时、吞吐、已有慢查询统计和资源数据，不根据单点断定原因。",
    guidanceEn:
      "Align latency, throughput, available slow query statistics and resource samples. Avoid diagnosing from one sample.",
    defaultEnabled: false,
  },
];

export const MISSING_RUNTIME: Record<NonNullable<BuiltinMcpSkill["requires"]>, string> = {
  docker: "未检测到 docker 命令",
  nginx: "未检测到 nginx 命令或 /etc/nginx 目录",
  systemd: "未检测到 systemctl 命令",
  database: "未检测到 mysql、mariadb、psql 或 redis-cli",
  dns: "未检测到 dig、getent 或 curl",
};

const TAG = "@@@";

/** 一次只读探测：只看命令在不在、目录在不在，不改任何配置。 */
export const MCP_PROBE_SCRIPT = [
  `echo ${TAG}docker; if command -v docker >/dev/null 2>&1; then echo yes; else echo no; fi`,
  `echo ${TAG}compose; if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then echo yes; else echo no; fi`,
  `echo ${TAG}nginx; if command -v nginx >/dev/null 2>&1 || test -d /etc/nginx; then echo yes; else echo no; fi`,
  `echo ${TAG}systemd; if command -v systemctl >/dev/null 2>&1; then echo yes; else echo no; fi`,
  `echo ${TAG}database; if command -v mysql >/dev/null 2>&1 || command -v mariadb >/dev/null 2>&1 || command -v psql >/dev/null 2>&1 || command -v redis-cli >/dev/null 2>&1; then echo yes; else echo no; fi`,
  `echo ${TAG}dns; if command -v dig >/dev/null 2>&1 || command -v getent >/dev/null 2>&1 || command -v curl >/dev/null 2>&1; then echo yes; else echo no; fi`,
].join("; ");

export function parseMcpProbe(stdout: string, sessionId: string, strict = false): McpEnvProbe {
  const sections = new Map<string, string>();
  let current = "";
  for (const raw of stdout.split(/\r?\n/)) {
    const line = raw.trim();
    if (line.startsWith(TAG)) {
      current = line.slice(TAG.length).trim();
      continue;
    }
    if (current && (line === "yes" || line === "no")) {
      sections.set(current, line);
      current = "";
    }
  }
  if (
    strict &&
    ["docker", "compose", "nginx", "systemd", "database", "dns"].some((key) => !sections.has(key))
  ) {
    throw new Error("Incomplete MCP probe");
  }
  const yes = (key: string) => sections.get(key) === "yes";
  return {
    sessionId,
    checkedAt: Date.now(),
    docker: yes("docker"),
    compose: yes("compose"),
    nginx: yes("nginx"),
    systemd: yes("systemd"),
    database: yes("database"),
    dns: yes("dns"),
    files: true,
    logs: true,
    inspect: true,
  };
}

/** 技能在当前服务器是否可用。 */
export function builtinAvailable(
  skill: BuiltinMcpSkill,
  probe: McpEnvProbe | null,
  connected: boolean,
): boolean {
  if (!connected) return false;
  if (!skill.requires) return true;
  return Boolean(probe?.[skill.requires]);
}
