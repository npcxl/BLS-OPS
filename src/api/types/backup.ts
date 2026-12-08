/**
 * 整机配置备份 / 恢复。
 *
 * 备份里**没有密钥**：凭据只带 id / 名称 / 用户名 / 类型，`secret_ref` 由后端
 * 清空。导入后需要重新绑定凭据，UI 必须把这件事说清楚。
 */

/** 一个分区的统计：总计 / 新增 / 冲突（本地已存在）。 */
export interface BackupSection {
  key: string;
  total: number;
  added: number;
  conflicts: number;
}

export interface BackupSummary {
  path: string;
  bytes: number;
  exported_at: number;
  servers: number;
  groups: number;
  credentials: number;
  known_hosts: number;
  projects: number;
  settings_included: boolean;
}

export interface BackupPreview {
  format: string;
  version: number;
  app_version: string;
  exported_at: number;
  sections: BackupSection[];
  /** 冲突项示例（`server: web-01`），最多 10 条。 */
  conflict_samples: string[];
  settings_included: boolean;
  /** 必须如实展示给用户的说明（凭据要重绑、格式偏旧…）。 */
  warnings: string[];
}

export interface BackupImportResult {
  added: number;
  overwritten: number;
  skipped: number;
  /** 备份里带的偏好，前端写入 localStorage。 */
  settings?: unknown;
}

/** 超能对话压缩备份（`.blschat`）导出摘要。 */
export interface ExtremeChatExportSummary {
  path: string;
  bytes: number;
  uncompressedBytes: number;
  exportedAt: number;
  workspaces: number;
  messages: number;
  tasks: number;
}

export interface ExtremeChatPreviewItem {
  id: string;
  title: string;
  server: string;
  messages: number;
  updatedAt: number;
}

/** 超能对话导入前校验预览（只读，不写库）。 */
export interface ExtremeChatImportPreview {
  serverMode?: "included" | "assign" | null;
  servers?: number;
  appVersion: string;
  exportedAt: number;
  bytes: number;
  workspaces: number;
  messages: number;
  tasks: number;
  items: ExtremeChatPreviewItem[];
}

/** 超能对话导入行为选项（在导入预览弹窗中由用户按需调整）。 */
export interface ExtremeChatImportOptions {
  /** 开启后将导入对话的活跃时间设为当前时刻（置顶显示）；关闭则保留原记录时间。 */
  pinToTop: boolean;
  /** 开启后给导入对话标题追加区分标识（如「（导入）」）；关闭则保持原标题不变。 */
  markImportedTitle: boolean;
  /** 标题后缀文案（按当前界面语言传入）。 */
  titleSuffix?: string;
  /** 跨机导入时按主机地址严格唯一匹配本机已有服务器；关闭或存在多台同地址服务器时避免误绑。 */
  matchServerByHost: boolean;
}

/** 超能对话导入结果（全量重分配 ID 后的新增对话列表）。 */
export interface ExtremeChatImportResult {
  importedWorkspaces: number;
  importedMessages: number;
  importedTasks: number;
  workspaces: Record<string, unknown>[];
}
