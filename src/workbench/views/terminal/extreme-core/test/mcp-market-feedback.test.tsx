import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { beforeEach, afterEach, expect, it, vi } from "vitest";
import { opsApi } from "@/api/ops-api";
import type { McpServerView } from "@/api/types/mcp";
import { i18n } from "@/i18n";
import { beginDownload, updateDownload, clearDownloadHistory, useMcpDownloads } from "../mcp-downloads";
import { ExtremeMcpPage } from "../view/ExtremeMcpPage";

let root: Root;
let holder: HTMLElement;
const service: McpServerView = {
  id: "remote", catalogId: "registry:demo", name: "Demo", binding: { scope: "global" },
  transport: "http", url: "https://mcp.example.com/api", enabled: true, defaultEnabled: true,
  command: "", args: [], env: [], headers: [{ name: "X-Other", hasValue: true }, { name: "authorization", hasValue: true }],
  tools: [], resources: [], prompts: [], status: "error", error: "HTTP 401 Unauthorized", updatedAt: 1,
};

beforeEach(async () => {
  await i18n.changeLanguage("zh-CN");
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.spyOn(opsApi, "mcpServerList").mockResolvedValue([service]);
  holder = document.body.appendChild(document.createElement("div"));
  root = createRoot(holder);
  await act(async () => root.render(<ExtremeMcpPage workspaceId="w" serverId="s" serverName="demo" connected />));
});

afterEach(async () => {
  await act(async () => root.unmount());
  holder.remove();
  clearDownloadHistory();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function type(input: HTMLInputElement, text: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

function button(name: string) {
  return [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === name)!;
}

it("短词不发出无效请求，结构化错误与没有匹配项分开显示", async () => {
  const search = vi.spyOn(opsApi, "mcpRegistrySearch")
    .mockRejectedValueOnce({ stage: "mcp", message: "MCP Registry 请求失败（HTTP 429）" })
    .mockResolvedValue({ servers: [] });
  const input = holder.querySelector<HTMLInputElement>('[data-testid="mcp-registry-search"]')!;
  await type(input, "  cs  ");
  await act(async () => input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
  expect(search).not.toHaveBeenCalled();
  expect(holder.textContent).toContain("至少 3 个字符");
  expect(button("搜索").disabled).toBe(true);
  await type(input, "css");
  await act(async () => button("搜索").click());
  expect(holder.textContent).not.toContain("[object Object]");
  expect(holder.textContent).toContain("搜索过于频繁");
  await act(async () => button("重试").click());
  expect(search).toHaveBeenLastCalledWith("css", null, 20);
  expect(holder.textContent).toContain("没有找到匹配");
  expect(holder.textContent).not.toContain("搜索过于频繁");
});

it("从下载记录补充授权，保留连接和其他请求头，只重新测试一次", async () => {
  const save = vi.spyOn(opsApi, "mcpServerSave").mockResolvedValue({ ...service, status: "unknown", error: null });
  const test = vi.spyOn(opsApi, "mcpServerTest").mockResolvedValue({
    ok: true, status: "connected", latencyMs: 1, resources: [], prompts: [],
    tools: [{ name: "example", enabled: true, readOnly: true, inputSchema: {} }],
  });
  await act(async () => {
    const token = beginDownload(service.catalogId!, service.name, false, service.id)!;
    updateDownload(token, { phase: "attention", result: "需要授权" });
  });
  await act(async () => holder.querySelector<HTMLButtonElement>('[data-testid="mcp-downloads"]')!.click());
  await act(async () => button("配置授权").click());
  const input = document.querySelector<HTMLInputElement>('[data-testid="mcp-access-token"]')!;
  expect(input.type).toBe("password");
  expect(button("保存并连接").disabled).toBe(true);
  await type(input, "Bearer example-value");
  await act(async () => button("保存并连接").click());
  expect(save).toHaveBeenCalledWith(expect.objectContaining({
    id: service.id, url: service.url,
    headers: [{ name: "X-Other", hasValue: true }, { name: "authorization", value: "Bearer example-value" }],
  }));
  expect(test).toHaveBeenCalledExactlyOnceWith(service.id);
  expect(useMcpDownloads.getState()[0].phase).toBe("done");
  expect(JSON.stringify(useMcpDownloads.getState())).not.toContain("example-value");
  expect(document.body.textContent).not.toContain("example-value");
});
