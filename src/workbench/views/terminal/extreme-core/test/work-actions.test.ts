import { expect, it } from "vitest";
import { workFields } from "../local-actions/settings";
import { parseFields, surfaceFor } from "../local-actions/intent";
import { DEFAULT_EXTREME_SETTINGS } from "@/stores/extreme-settings-store";
import { canSuggest, readSuggestion } from "../local-actions/suggest";

it("AI 只建议公开选项，不能提交越权、无效或重复值", () => {
  const fields = workFields([]);
  expect(readSuggestion('[["autoReconnect",1]]', fields)).toMatchObject([{ id: "autoReconnect", next: false }]);
  expect(readSuggestion('[["replyLanguage",null]]', fields)).toMatchObject([
    { id: "replyLanguage", next: undefined },
  ]);
  for (const raw of [
    '[["defaultPermission",2]]',
    '[["autoReconnect",5]]',
    '[["autoReconnect",0],["autoReconnect",1]]',
    '[["run_shell",0]]',
    '[["protect","/opt"]]',
  ]) {
    expect(readSuggestion(raw, fields)).toEqual([]);
  }
  expect(canSuggest("帮我设置 Work 的 API Key")).toBe(false);
  expect(canSuggest("把 Work 的回复变得更简洁一些")).toBe(true);
});

it("每个 Work 偏好都有对话入口，忽略内部版本号", () => {
  const fields = workFields([]);
  const covered = new Set(fields.map((x) => x.id.split(".")[0]));
  // The model variant picker appears only when a child provider is selected.
  for (const name of Object.keys(DEFAULT_EXTREME_SETTINGS)) {
    if (name !== "version" && name !== "childModel") expect(covered.has(name), name).toBe(true);
  }
});
it.each([
  ["帮我把自动重连关闭", "autoReconnect", false],
  ["开启后台通知", "notifications.enabled", true],
  ["把任务失败通知关掉", "notifications.failed", false],
  ["设置命令超时为5分钟", "commandTimeoutSeconds", 300],
  ["把最大轮数设置为60轮", "maxRounds", 60],
  ["数据库查询超时改成120秒", "databaseTimeoutSeconds", 120],
  ["默认回复语言改成英文", "replyLanguage", "en"],
  ["默认上下文范围设为仅本条", "defaultContext", "only"],
  ["修改提示音音量到 45%", "soundVolume", 45],
  ["把默认权限调整为只读", "defaultPermission", "readonly"],
  ["关闭删除前备份", "beforeDelete", false],
  ["备份保留期限设为90天", "retention", 90],
  ["Turn off auto reconnect", "autoReconnect", false],
] as const)("Work 设置指令 %s", (text, id, next) => {
  expect(parseFields(text, workFields([]))?.edits).toMatchObject([{ id, next }]);
});
it("不把普通运维、否定和引用当成设置变更", () => {
  for (const text of [
    "怎么关闭自动重连？",
    "不要修改默认权限",
    "分析“关闭自动重连”",
    "帮我修改 Nginx 配置",
    "检查 CPU 使用率",
    "部署 HTML，10分钟后发布",
  ]) {
    expect(parseFields(text, workFields([])), text).toBeUndefined();
    expect(surfaceFor(text), text).toBeUndefined();
  }
  expect(parseFields("命令超时设置为13秒", workFields([]))?.edits[0].next).toBeUndefined();
  expect(parseFields("关闭自动重连，打开后台通知", workFields([]))?.edits).toHaveLength(2);
});
it.each([
  ["添加模型", "settings"],
  ["打开权限设置", "permissions"],
  ["新建数据库连接", "new-task"],
  ["新增服务器", "new-task"],
  ["新建 MCP 连接", "mcp"],
  ["导入会话", "settings"],
  ["添加记忆：仅测试", "memory"],
  ["打开安全中心", "security"],
  ["管理通知渠道", "security"],
  ["打开自动化任务", "automations"],
  ["打开远程文件", "pane"],
  ["打开任务历史", "history"],
  ["置顶当前对话", "pin"],
  ["清空当前上下文", "clear"],
])("内容入口 %s", (text, page) => expect(surfaceFor(text)?.page).toBe(page));
