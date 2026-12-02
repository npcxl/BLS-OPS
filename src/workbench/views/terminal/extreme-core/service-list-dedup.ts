import type { ServiceListItem, ServiceListPayload } from "@/api/types/agent";

/**
 * 服务卡片已经固定展示的字段表头集合（规范化后匹配）。
 *
 * 规则：只有当 Markdown 表格的**全部表头**都落在这个集合内时，才视为"没有新增有用字段"；
 * 只要出现任意未涵盖列（如「验证结果」「HTTP 探测」「证书到期」「CPU」「内存」「变更前/后」
 * 等检测或对比字段），即立刻保留该表格，绝不误删。
 */
const CARD_COVERED_HEADER_TOKENS = [
  // 序号 / 标识
  "#",
  "序号",
  "编号",
  "id",
  "容器id",
  "containerid",
  "serviceid",
  // 名称
  "名称",
  "服务",
  "服务名",
  "服务名称",
  "容器",
  "容器名",
  "容器名称",
  "站点",
  "站点名",
  "单元",
  "资源",
  "工作负载",
  "实例",
  "name",
  "service",
  "servicename",
  "container",
  "containername",
  "unit",
  "site",
  "workload",
  "resource",
  "instance",
  // 类型
  "类型",
  "类别",
  "服务类型",
  "type",
  "kind",
  "category",
  // 状态
  "状态",
  "运行状态",
  "当前状态",
  "健康状态",
  "运行时间",
  "status",
  "state",
  "health",
  "uptime",
  // 摘要（卡片第二行已展示镜像 / 端口 / 项目 / 域名 / 路径等摘要）
  "简要信息",
  "摘要",
  "说明",
  "描述",
  "备注",
  "信息",
  "详情",
  "镜像",
  "端口",
  "端口映射",
  "映射端口",
  "暴露端口",
  "项目",
  "compose",
  "compose项目",
  "域名",
  "配置",
  "配置文件",
  "配置路径",
  "路径",
  "所属服务器",
  "服务器",
  "主机",
  "summary",
  "info",
  "details",
  "description",
  "note",
  "notes",
  "image",
  "port",
  "ports",
  "project",
  "domain",
  "domains",
  "config",
  "configpath",
  "path",
  "server",
  "host",
  // 操作
  "操作",
  "动作",
  "action",
  "actions",
];

const CARD_COVERED_SET = new Set(CARD_COVERED_HEADER_TOKENS);

const FENCE_RE = /^\s*(`{3,}|~{3,})/;
const DELIMITER_ROW_RE = /^\s*\|?\s*:?-{3,}:?\s*(?:\|\s*:?-{3,}:?\s*)+\|?\s*$/;

function normalizeHeader(cell: string): string {
  return stripInlineMarkdown(cell)
    .toLowerCase()
    .replace(/[\s/_（）()【】[\]·•:：-]+/g, "");
}

function isCardCoveredHeader(cell: string): boolean {
  const raw = stripInlineMarkdown(cell).trim();
  if (!raw) return true;
  const full = normalizeHeader(raw);
  if (CARD_COVERED_SET.has(full)) return true;
  // 支持斜杠/顿号组合表头，例如「镜像 / 端口」「端口/路径」「名称（容器）」：
  // 拆出的每一段都必须在卡片已涵盖集合内，只要有一段不是（如「状态 / CPU」），就返回 false。
  const parts = raw
    .split(/[/、,&+｜|]+/)
    .map((part) => normalizeHeader(part))
    .filter(Boolean);
  return parts.length > 1 && parts.every((part) => CARD_COVERED_SET.has(part));
}

function stripInlineMarkdown(text: string): string {
  return text
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/__([^_]+)__/g, "$1")
    .replace(/\*([^*]+)\*/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/\\\|/g, "|")
    .trim();
}

/** 仅用于只读检查单元格内容；遵守 `\|` 转义，绝不重写被保留的表格原文。 */
function splitTableRow(line: string): string[] {
  let trimmed = line.trim();
  if (trimmed.startsWith("|")) trimmed = trimmed.slice(1);
  if (trimmed.endsWith("|") && !trimmed.endsWith("\\|")) {
    trimmed = trimmed.slice(0, -1);
  }
  const cells: string[] = [];
  let cur = "";
  for (let i = 0; i < trimmed.length; i += 1) {
    const ch = trimmed[i];
    if (ch === "\\" && i + 1 < trimmed.length && trimmed[i + 1] === "|") {
      cur += "\\|";
      i += 1;
      continue;
    }
    if (ch === "|") {
      cells.push(cur.trim());
      cur = "";
      continue;
    }
    cur += ch;
  }
  cells.push(cur.trim());
  return cells;
}

function normalizeId(raw: string): string {
  return raw.trim().replace(/^\/+/, "").toLowerCase();
}

function aliasesForItem(item: ServiceListItem): string[] {
  const aliases = new Set<string>();
  const add = (value: string | null | undefined) => {
    if (!value) return;
    const norm = normalizeId(value);
    if (norm.length >= 2) aliases.add(norm);
  };

  add(item.name);
  if (item.name.endsWith(".service")) {
    add(item.name.slice(0, -".service".length));
  }
  switch (item.target.kind) {
    case "docker":
      add(item.target.containerName);
      add(item.target.containerId);
      if (item.target.containerId.length >= 12) {
        add(item.target.containerId.slice(0, 12));
      }
      break;
    case "compose":
      add(item.target.service);
      add(`${item.target.project}/${item.target.service}`);
      add(`${item.target.project}-${item.target.service}`);
      if (item.target.containerId) {
        add(item.target.containerId);
        if (item.target.containerId.length >= 12) {
          add(item.target.containerId.slice(0, 12));
        }
      }
      break;
    case "systemd":
      add(item.target.unit);
      if (item.target.unit.endsWith(".service")) {
        add(item.target.unit.slice(0, -".service".length));
      }
      break;
    case "k8s":
      add(item.target.resourceName);
      add(`${item.target.namespace}/${item.target.resourceName}`);
      break;
    case "nginx_site":
      add(item.target.siteName);
      add(item.target.configPath);
      for (const domain of item.target.serverNames ?? []) add(domain);
      break;
    case "nginx_instance":
      add("nginx");
      if (item.target.unit) add(item.target.unit);
      if (item.target.containerId) add(item.target.containerId);
      break;
    case "supervisor":
      add(item.target.program);
      break;
    case "pm2":
      add(item.target.appName);
      break;
    case "unknown":
      add(item.target.identifier);
      break;
  }
  return [...aliases];
}

function matchRowToService(
  rowCells: string[],
  itemAliasGroups: { serviceId: string; aliases: string[] }[],
): string | null {
  const normalizedCells = rowCells
    .map((cell) => normalizeId(stripInlineMarkdown(cell)))
    .filter(Boolean);
  if (normalizedCells.length === 0) return null;

  for (const group of itemAliasGroups) {
    for (const cell of normalizedCells) {
      for (const alias of group.aliases) {
        if (cell === alias) return group.serviceId;
        // 兼容形如 `bls-web (nginx)` 或 `bls-web · prod` 的首 token 写法
        const firstToken = cell.split(/[\s(（·•,，]+/)[0] ?? "";
        if (firstToken && firstToken === alias) return group.serviceId;
      }
    }
  }
  return null;
}

function looksLikeTableRow(line: string): boolean {
  const trimmed = line.trim();
  if (!trimmed || !trimmed.includes("|")) return false;
  return splitTableRow(trimmed).length >= 2;
}

/**
 * 前端兜底去重：仅在同一轮确实存在结构化服务卡片时生效。
 *
 * 当模型在 `show_service_list` 成功之后仍在正文里重复输出一张 Markdown 表格，
 * 且该表格同时满足：
 * 1. 表头全部落在服务卡片已展示字段范围内（没有新增检测结果、资源指标、对比列等有用字段）；
 * 2. 数据行能明确匹配到本轮服务卡片里的同一批服务（覆盖率 ≥ 80%，且多服务时至少命中 2 项）；
 * 则省略这张重复表格，保留其余结论与说明文字。
 *
 * 普通对比表、检测结果表、带新增字段的表格，以及本轮没有服务卡片时的表格一律完整保留。
 */
export function stripDuplicateServiceTables(
  markdown: string,
  serviceLists: ServiceListPayload[],
  opts: { allowTrailingUnclosed?: boolean } = {},
): string {
  if (!markdown || serviceLists.length === 0) return markdown;
  const items = serviceLists.flatMap((list) => list.items);
  if (items.length === 0) return markdown;

  const itemAliasGroups = items.map((item) => ({
    serviceId: item.serviceId,
    aliases: aliasesForItem(item),
  }));

  const lines = markdown.split(/\r?\n/);
  const kept: string[] = [];
  let inFence: { char: string; len: number } | null = null;
  let removedAny = false;

  let i = 0;
  while (i < lines.length) {
    const line = lines[i] ?? "";
    const fence = FENCE_RE.exec(line);
    if (fence) {
      const marker = fence[1] ?? "";
      if (!inFence) {
        inFence = { char: marker[0] ?? "`", len: marker.length };
      } else if (marker[0] === inFence.char && marker.length >= inFence.len) {
        inFence = null;
      }
      kept.push(line);
      i += 1;
      continue;
    }

    if (
      !inFence &&
      i + 2 < lines.length &&
      looksLikeTableRow(line) &&
      DELIMITER_ROW_RE.test(lines[i + 1] ?? "")
    ) {
      let end = i + 2;
      while (end < lines.length && looksLikeTableRow(lines[end] ?? "")) {
        end += 1;
      }
      const isTrailingUnclosed = end === lines.length;
      const headers = splitTableRow(line);
      const bodyLines = lines.slice(i + 2, end);

      const canCheck = !isTrailingUnclosed || opts.allowTrailingUnclosed !== false;
      const shouldOmit =
        canCheck &&
        bodyLines.length > 0 &&
        headers.length >= 2 &&
        headers.every(isCardCoveredHeader) &&
        (() => {
          const matchedIds = new Set<string>();
          let matchedRows = 0;
          for (const rowLine of bodyLines) {
            const hit = matchRowToService(splitTableRow(rowLine), itemAliasGroups);
            if (hit) {
              matchedRows += 1;
              matchedIds.add(hit);
            }
          }
          const minUnique = items.length >= 2 ? 2 : 1;
          return (
            matchedIds.size >= minUnique &&
            matchedRows / bodyLines.length >= 0.8
          );
        })();

      if (shouldOmit) {
        removedAny = true;
        i = end;
        continue;
      }

      kept.push(...lines.slice(i, end));
      i = end;
      continue;
    }

    kept.push(line);
    i += 1;
  }

  if (!removedAny) return markdown;
  return kept
    .join("\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}
