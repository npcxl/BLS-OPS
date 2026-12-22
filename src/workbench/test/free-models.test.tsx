import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { opsApi } from "@/api/ops-api";
import { freeSourceFor, freeSources, useFreeModels } from "@/stores/free-models";
import { ChatModelMenu } from "../ai-models";
import { useProviderChoices } from "../views/terminal/extreme-core/use-provider-choices";
import { AiProviderSettings, ConnectPreset } from "../settings-ai";

const router = freeSources[0];
const code = freeSources[1];
const flash = "test/flash:free";
const pro = "other-pro-free";
const connection = {
  id: "my-router", name: "My connection", baseUrl: router.baseUrl, model: "normal",
  contextWindow: 0, budgets: [], efforts: [], capabilityKnown: false, updatedAt: 1, isDefault: false,
};
const initial = useFreeModels.getState().catalogs;
let root: Root | null;
let host: HTMLElement;

beforeAll(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18n.changeLanguage("zh-CN");
});
afterEach(async () => {
  if (root) await act(async () => root?.unmount());
  host?.remove();
  root = null;
  vi.restoreAllMocks();
  vi.useRealTimers();
  useFreeModels.setState({ catalogs: initial });
});
async function render(node: ReactNode) {
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root!.render(node));
}
async function click(selector: string) {
  const element = document.body.querySelector<HTMLButtonElement>(selector);
  expect(element, selector).toBeTruthy();
  await act(async () => element!.click());
}
function publicCatalog() {
  return vi.spyOn(opsApi, "aiFreeModels").mockImplementation(async (source) =>
    source === router.id ? [flash, flash] : [pro]);
}

describe("已接入服务商自动刷新", () => {
  const first = { ...connection, id: "saved-a" };
  const second = { ...connection, id: "saved-b", model: "second" };
  const advance = async (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });

  it("快速划过不请求，停留后拉取，五分钟内不重复请求，过期后仍保留列表并防抖", async () => {
    vi.useFakeTimers();
    const fetch = vi.spyOn(opsApi, "aiProviderModels").mockResolvedValue(["new-model"]);
    await render(<ChatModelMenu providers={[first, second]} active={first} onPick={vi.fn()} />);
    vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(300);
    const hover = async (type: "pointerover" | "pointerout") => act(async () => {
      host.querySelector('[data-provider="saved-b"]')!.dispatchEvent(
        new PointerEvent(type, { bubbles: true, pointerType: "mouse" }));
    });
    await advance(2000);
    await hover("pointerover");
    await advance(400);
    expect(host.querySelector('[role="option"][title="second"]')).toBeTruthy();
    await hover("pointerout");
    await advance(1500);
    expect(fetch).not.toHaveBeenCalled();
    await hover("pointerover");
    await advance(100);
    await advance(1200);
    expect(fetch).toHaveBeenCalledExactlyOnceWith({ id: second.id });
    expect(host.querySelector('[role="option"][title="new-model"]')).toBeTruthy();
    expect(host.querySelector('[role="option"][title="second"]')).toBeNull();
    await click('[data-provider="saved-b"]');
    await advance(300_000);
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(host.querySelector('[role="option"][title="new-model"]')).toBeTruthy();
    await click('[data-provider="saved-b"]');
    await advance(1000);
    await click('[data-provider="saved-b"]');
    await hover("pointerout");
    await advance(1199);
    expect(fetch).toHaveBeenCalledTimes(1);
    await advance(1);
    expect(fetch).toHaveBeenCalledTimes(2);
  });

  it("Work 首次加载直接使用已存目录，搜索也只匹配接口返回的型号", async () => {
    vi.useFakeTimers();
    vi.spyOn(opsApi, "aiProviderList").mockResolvedValue([{
      id: "db-cold", enabled: true, name: "My connection", updated_at: 12, has_api_key: true,
      base_url: "https://api.deepseek.com/v1", model: "deepseek-v4-pro",
      model_ids: ["api-only"], catalog_fetched_at: Date.now(),
    }] as never);
    const fetch = vi.spyOn(opsApi, "aiProviderModels").mockResolvedValue([]);
    function WorkMenu() {
      const rows = useProviderChoices(true, "db-cold");
      return rows.length ? <ChatModelMenu providers={rows} active={rows[0]} onPick={vi.fn()} /> : null;
    }
    await render(<WorkMenu />);
    await click('[data-provider="db-cold"]');
    await advance(2500);
    expect(fetch).not.toHaveBeenCalled();
    expect(host.querySelectorAll('[role="option"]')).toHaveLength(1);
    expect(host.querySelector('[role="option"]')?.getAttribute("title")).toBe("api-only");
    const input = host.querySelector<HTMLInputElement>('input[aria-label="搜索服务商"]')!;
    const search = async (value: string) => act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await search("deepseek-v4-pro");
    expect(host.querySelector('[data-provider="db-cold"]')).toBeNull();
    await search("api-only");
    expect(host.querySelector('[data-provider="db-cold"]')).toBeTruthy();
  });

  it("数据库目录直接展示，刷新失败或空结果不回退到预设，成功后整体替换", async () => {
    vi.useFakeTimers();
    const provider = { ...connection, id: "db", baseUrl: "https://api.deepseek.com/v1",
      configuredModel: "deepseek-v4-pro", model: "old-selection",
      catalog: { ids: ["api-2", "api-1"], fetchedAt: Date.now() - 600_000 } };
    const fetch = vi.spyOn(opsApi, "aiProviderModels").mockRejectedValueOnce(new Error("offline"))
      .mockResolvedValueOnce([]).mockResolvedValueOnce(["fresh-2", "fresh-1"]);
    const pick = vi.fn();
    await render(<ChatModelMenu providers={[provider]} active={provider} onPick={pick} />);
    const options = () => [...host.querySelectorAll('[role="option"]')].map(item => item.getAttribute("title"));
    expect(options()).toEqual(["api-2", "api-1"]);
    await click('[data-provider="db"]');
    await advance(1200);
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(host.textContent).toContain("已保留上次获取的 2 个模型");
    expect(options()).toEqual(["api-2", "api-1"]);
    await click('[aria-label="获取模型列表"]');
    expect(options()).toEqual(["api-2", "api-1"]);
    await click('[aria-label="获取模型列表"]');
    expect(options()).toEqual(["fresh-2", "fresh-1"]);
    expect(pick).not.toHaveBeenCalled();
    await click('[role="option"][title="fresh-1"]');
    expect(pick).toHaveBeenCalledWith("db", "fresh-1");
  });

  it("重新打开时直接用刚入库的目录，服务商配置改变后不复用旧连接结果", async () => {
    vi.useFakeTimers();
    const provider = { ...connection, id: "persisted", catalog: { ids: ["persisted-id"], fetchedAt: Date.now() } };
    const fetch = vi.spyOn(opsApi, "aiProviderModels").mockResolvedValue(["new-id"]);
    const menu = (item: typeof connection) => <ChatModelMenu providers={[item]} active={item} onPick={vi.fn()} />;
    await render(menu(provider));
    await click('[data-provider="persisted"]');
    await advance(2000);
    expect(fetch).not.toHaveBeenCalled();
    expect(host.querySelector('[role="option"]')?.getAttribute("title")).toBe("persisted-id");
    await click('[aria-label="获取模型列表"]');
    expect(host.querySelector('[role="option"]')?.getAttribute("title")).toBe("new-id");
    await act(async () => root!.render(menu({ ...connection, id: "persisted", updatedAt: 2 })));
    expect(host.querySelector('[role="option"][title="new-id"]')).toBeNull();
  });

  it("切换连接取消旧计时，手动刷新立即执行，在途请求合并且晚到结果不串到别的连接", async () => {
    vi.useFakeTimers();
    let resolve!: (ids: string[]) => void;
    const fetch = vi.spyOn(opsApi, "aiProviderModels")
      .mockImplementationOnce(() => new Promise((done) => { resolve = done; }))
      .mockRejectedValue(new Error("offline"));
    await render(<ChatModelMenu providers={[first, { ...second, updatedAt: 2 }]} onPick={vi.fn()} />);
    await click('[data-provider="saved-b"]');
    await advance(900);
    await click('[data-provider="saved-a"]');
    await click('[aria-label="获取模型列表"]');
    expect(fetch).toHaveBeenCalledExactlyOnceWith({ id: first.id });
    await click('[data-provider="saved-a"]');
    await advance(2000);
    expect(fetch).toHaveBeenCalledTimes(1);
    await click('[data-provider="saved-b"]');
    await act(async () => resolve(["only-a"]));
    await advance(1200);
    expect(fetch).toHaveBeenLastCalledWith({ id: second.id });
    expect(host.textContent).not.toContain("only-a");
    expect(host.textContent).toContain("未获取到列表");
    expect(host.querySelector('[role="option"][title="second"]')).toBeTruthy();
  });

  it("切换到预设和当前免费后不触发已接入目录查询", async () => {
    vi.useFakeTimers();
    publicCatalog();
    await useFreeModels.getState().refresh();
    const fetch = vi.spyOn(opsApi, "aiProviderModels").mockResolvedValue([]);
    await render(<ChatModelMenu providers={[first]} onPick={vi.fn()} onSetup={vi.fn()} />);
    await click('[data-provider="saved-a"]');
    await click('[role="radio"][aria-label="预设"]');
    await click('[data-provider="catalog:qwen"]');
    await advance(2000);
    await click('[role="radio"][aria-label="当前免费"]');
    await click('[data-provider="saved-a"]');
    await advance(2000);
    expect(fetch).not.toHaveBeenCalled();
  });
});

describe("免费模型发现", () => {
  it("并发刷新合并请求，分来源去重；核价失败或过期撤下标签，重新打开可恢复", async () => {
    vi.useFakeTimers();
    const lookup = publicCatalog();
    const { refresh, refreshIfStale } = useFreeModels.getState();
    await Promise.all([refresh(), refresh()]);
    expect(lookup).toHaveBeenCalledTimes(2);
    expect(useFreeModels.getState().catalogs.openrouter.ids).toEqual([flash]);
    lookup.mockRejectedValueOnce(new Error("offline"));
    await refresh();
    expect(useFreeModels.getState().catalogs.openrouter).toMatchObject({ status: "error", ids: [] });
    expect(useFreeModels.getState().catalogs.opencode.ids).toEqual([pro]);
    await vi.advanceTimersByTimeAsync(30 * 60_000);
    expect(useFreeModels.getState().catalogs.opencode.ids).toEqual([]);
    refreshIfStale();
    await vi.advanceTimersByTimeAsync(0);
    expect(useFreeModels.getState().catalogs.openrouter.ids).toEqual([flash]);
  });

  it("已配置连接可直接选择免费型号，自建代理上的同名型号不继承价格", async () => {
    publicCatalog();
    await useFreeModels.getState().refresh();
    expect(freeSourceFor(router.baseUrl + "/")).toBe(router);
    expect(freeSourceFor(router.baseUrl + "/proxy")).toBeUndefined();
    const pick = vi.fn();
    const setup = vi.fn();
    const custom = { ...connection, id: "local", baseUrl: "https://other.example/v1", model: flash };
    await render(<ChatModelMenu providers={[connection, custom]} active={custom} onPick={pick} onSetup={setup} />);
    expect(host.querySelector('[data-provider="catalog:openrouter"]')).toBeNull();
    await click('[data-provider="local"]');
    expect(host.querySelector('[role="option"]')?.textContent).not.toContain("当前免费");
    await click('[data-provider="my-router"]');
    expect(host.querySelector('[role="option"][title="test/flash:free"]')).toBeNull();
    await click('[role="radio"][aria-label="当前免费"]');
    expect(host.querySelector('[data-provider="local"]')).toBeNull();
    expect(host.querySelector('[role="option"][title="normal"]')).toBeNull();
    await click('[data-provider="my-router"]');
    expect(host.querySelectorAll('[role="option"][title="test/flash:free"]')).toHaveLength(1);
    expect(host.querySelector('[title="test/flash:free"]')?.textContent).toContain("当前免费");
    await click('[role="option"][title="test/flash:free"]');
    expect(pick).toHaveBeenCalledWith("my-router", flash);
    expect(setup).not.toHaveBeenCalled();
  });

  it("免费目录尚未加载时也能搜索国内服务商，选择百炼的非默认型号后只请求输入密钥", async () => {
    const setup = vi.fn();
    const pick = vi.fn();
    await render(<ChatModelMenu providers={[]} onPick={pick} onSetup={setup} />);
    expect(host.textContent).toContain("国内服务商");
    expect(host.querySelector('[data-provider="catalog:qwen"] img')).toBeTruthy();
    expect(host.querySelectorAll("[data-provider] img")).toHaveLength(host.querySelectorAll("[data-provider]").length);
    expect(host.textContent).toContain("百度千帆");
    expect(host.textContent).toContain("腾讯混元");
    const input = host.querySelector<HTMLInputElement>('input[aria-label="搜索服务商"]')!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "通义千问");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(host.querySelectorAll("[data-provider]")).toHaveLength(1);
    await click('[data-provider="catalog:qwen"]');
    expect(setup).not.toHaveBeenCalled();
    await click('[role="option"][title="qwen-max"]');
    expect(setup).toHaveBeenCalledWith({
      source: { id: "qwen", name: "阿里云百炼", baseUrl: "https://dashscope.aliyuncs.com/compatible-mode/v1" },
      model: "qwen-max",
    });
    expect(pick).not.toHaveBeenCalled();
  });

  it("第一次打开未配置服务商时先展示目录，点击后只预填连接，不发送请求也不自动保存", async () => {
    publicCatalog();
    const save = vi.spyOn(opsApi, "aiProviderSave");
    const run = vi.spyOn(opsApi, "aiAgentRun");
    await useFreeModels.getState().refresh();
    const pick = vi.fn();
    const setup = vi.fn();
    await render(<ChatModelMenu providers={[]} onPick={pick} onSetup={setup} />);
    expect(host.querySelector('[data-provider="catalog:opencode"]')).toBeNull();
    await click('[role="radio"][aria-label="当前免费"]');
    await click('[data-provider="catalog:opencode"]');
    await click('[role="option"][title="other-pro-free"]');
    expect(setup).toHaveBeenCalledWith({ source: code, model: pro });
    expect(pick).not.toHaveBeenCalled();
    await act(async () => root!.render(<ConnectPreset item={setup.mock.calls[0][0]} onClose={vi.fn()} onConnected={vi.fn()} />));
    const input = (name: string) => document.body.querySelector<HTMLInputElement>('[data-testid="provider-' + name + '"]')!;
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain(code.baseUrl);
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain("Other-Pro-Free");
    expect(document.querySelector(`[role="dialog"] [title="${pro}"]`)).toBeTruthy();
    expect(document.querySelectorAll('[role="dialog"] input')).toHaveLength(1);
    expect(input("api-key").value).toBe("");
    expect(save).not.toHaveBeenCalled();
    expect(run).not.toHaveBeenCalled();
  });

  it("已有连接从设置选择型号，保留原连接和密钥引用，取消后无写入", async () => {
    publicCatalog();
    await useFreeModels.getState().refresh();
    vi.spyOn(opsApi,"aiProviderList").mockResolvedValue([{
      id: "saved", name: "我的连接", model: "paid", base_url: router.baseUrl, enabled: true, has_api_key: true,
      max_output_tokens: 2000, timeout_seconds: 30, is_default: false, allow_insecure_http: false,
    }] as never);
    const save = vi.spyOn(opsApi,"aiProviderSave");
    await render(<AiProviderSettings />);
    await click('[role="radio"][aria-label="当前免费"]');
    await click('details button[title="test/flash:free"]');
    expect(document.body.querySelector<HTMLInputElement>('[data-testid="provider-name"]')!.value).toBe("我的连接");
    expect(document.body.querySelector<HTMLInputElement>('[data-testid="provider-model"]')!.value).toBe(flash);
    expect(document.body.querySelector<HTMLInputElement>('[data-testid="provider-api-key"]')!.value).toBe("");
    expect(save).not.toHaveBeenCalled();
  });

  it("当前使用的服务商与模型始终排在菜单最顶部", async () => {
    const first = {
      ...connection,
      id: "saved-a",
      name: "DeepSeek",
      model: "deepseek-flash",
      catalog: { ids: ["deepseek-chat", "deepseek-flash"], fetchedAt: Date.now() },
    };
    const active = {
      ...connection,
      id: "saved-b",
      name: "OpenAI",
      baseUrl: "https://api.openai.com/v1",
      model: "gpt-6.3-astra",
      catalog: { ids: ["gpt-4o-mini", "gpt-6.3-astra", "gpt-5.2"], fetchedAt: Date.now() },
    };
    await render(<ChatModelMenu providers={[first, active]} active={active} onPick={vi.fn()} />);
    const providerIds = [...host.querySelectorAll("[data-provider]")].map((el) => el.getAttribute("data-provider"));
    expect(providerIds).toEqual(["saved-b", "saved-a"]);
    const options = [...host.querySelectorAll('[role="option"]')].map((el) => el.getAttribute("title"));
    expect(options).toEqual(["gpt-6.3-astra", "gpt-4o-mini", "gpt-5.2"]);
  });
});
