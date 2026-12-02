import { describe, expect, it } from "vitest";
import type { ServiceListItem } from "@/api/types/agent";
import {
  serviceFieldValue,
  serviceLabel,
  serviceReason,
  serviceStatusLabel,
  serviceSummaryText,
} from "../service-i18n";

/** 只保留断言用到的英文覆盖；未覆盖的 key 原样返回（和 i18next 行为一致）。 */
const EN: Record<string, string> = {
  概览: "Overview",
  运行状态: "Status",
  端口: "Ports",
  "镜像 ({{name}})": "Image ({{name}})",
  "站点配置 ({{name}})": "Site config ({{name}})",
  重启策略: "Restart policy",
  无: "None",
  未运行: "Not running",
  已启用: "Enabled",
  未启用: "Disabled",
  "nginx -t": "nginx -t",
  语法正常: "Syntax OK",
  存在语法错误: "Syntax error",
  仅容器内部暴露: "Container-internal only",
  未声明容器端口: "No container port declared",
  "解析 Kubernetes 资源详情失败：{{error}}": "Failed to parse Kubernetes details: {{error}}",
  "由 {{manager}} 管理": "Managed by {{manager}}",
  "{{n}} 个站点配置 · {{path}}": "{{n}} site configs · {{path}}",
  运行中: "Running",
  已停止: "Stopped",
  失败: "Failed",
  重启中: "Restarting",
  降级: "Degraded",
  未知: "Unknown",
};

function t(key: string, options?: Record<string, unknown>): string {
  const template = EN[key] ?? key;
  if (!options) return template;
  return template.replace(/\{\{\s*(\w+)\s*\}\}/g, (_, name: string) =>
    String(options[name] ?? ""),
  );
}

describe("服务详情的后端固定文案", () => {
  it("分组标题 / 字段名跟随界面语言，复合字段名只翻译前缀", () => {
    expect(serviceLabel("概览", t)).toBe("Overview");
    expect(serviceLabel("端口", t)).toBe("Ports");
    expect(serviceLabel("镜像 (nginx)", t)).toBe("Image (nginx)");
    expect(serviceLabel("站点配置 (shop.conf)", t)).toBe("Site config (shop.conf)");
  });

  it("用户数据（名称 / 镜像 / 路径）原样保留", () => {
    expect(serviceLabel("my-service", t)).toBe("my-service");
    expect(serviceLabel("仓库镜像:1.0", t)).toBe("仓库镜像:1.0");
  });

  it("字段值只在对应字段的白名单里翻译", () => {
    expect(serviceFieldValue("重启策略", "无", t)).toBe("None");
    expect(serviceFieldValue("运行状态", "未运行", t)).toBe("Not running");
    expect(serviceFieldValue("站点状态", "已启用", t)).toBe("Enabled");
    expect(serviceFieldValue("nginx -t", "存在语法错误", t)).toBe("Syntax error");
    expect(serviceFieldValue("nginx -t", "语法正常", t)).toBe("Syntax OK");
    expect(serviceFieldValue("容器名称", "无", t)).toBe("无");
    expect(serviceFieldValue("镜像", "已启用", t)).toBe("已启用");
  });

  it("端口没有宿主映射时的说明也翻译", () => {
    expect(serviceFieldValue("80/tcp", "仅容器内部暴露", t)).toBe("Container-internal only");
  });

  it("空状态原因翻译，未知原因（含 k8s 动态错误）保守处理", () => {
    expect(serviceReason("未声明容器端口", t)).toBe("No container port declared");
    expect(serviceReason("解析 Kubernetes 资源详情失败：boom", t)).toBe(
      "Failed to parse Kubernetes details: boom",
    );
    expect(serviceReason("连接中断：socket closed", t)).toBe("连接中断：socket closed");
  });
});

describe("服务状态文案", () => {
  it("裸状态按枚举翻译，带真实数据的服务器状态保持原样", () => {
    expect(serviceStatusLabel("running", "running", t)).toBe("Running");
    expect(serviceStatusLabel("stopped", "", t)).toBe("Stopped");
    expect(serviceStatusLabel("running", "Up 4 months", t)).toBe("Up 4 months");
    expect(serviceStatusLabel("running", "active (running)", t)).toBe("active (running)");
    expect(serviceStatusLabel("enabled", "已启用", t)).toBe("Enabled");
    expect(serviceStatusLabel("disabled", "未启用", t)).toBe("Disabled");
  });

  it("nginx 的托管方式按固定句式翻译", () => {
    expect(serviceStatusLabel("running", "managed by docker", t)).toBe("Managed by docker");
  });
});

describe("服务列表摘要", () => {
  const base = {
    serviceId: "svc-1",
    kind: "nginx_instance",
    name: "nginx",
    status: "running",
    statusText: "running",
    summary: "4 个站点配置 · /etc/nginx/nginx.conf",
    target: {},
    actions: [],
    verifiedAt: 1,
  } as unknown as ServiceListItem;

  it("nginx 实例的数量句跟随语言", () => {
    expect(serviceSummaryText(base, t)).toBe("4 site configs · /etc/nginx/nginx.conf");
  });

  it("镜像 / 端口摘要属于数据，不翻译", () => {
    expect(serviceSummaryText({ ...base, summary: "nginx:1.27 · 0.0.0.0:80->80/tcp" }, t)).toBe(
      "nginx:1.27 · 0.0.0.0:80->80/tcp",
    );
  });
});
