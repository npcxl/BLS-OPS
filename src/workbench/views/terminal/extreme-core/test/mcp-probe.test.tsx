import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { opsApi } from "@/api/ops-api";
import { i18n } from "@/i18n";
import { useExtremeMcpSelection } from "@/stores/extreme-mcp-selection";
import { McpBuiltinSection } from "../view/McpBuiltinSection";
import { useMcpCapabilities, type McpCapabilityState } from "../view/use-mcp-capabilities";
import { useBuiltinMcpProbe } from "../view/use-builtin-mcp-probe";

const valid = {
  stdout: "welcome\r\n@@@docker\r\nyes\r\n@@@compose\nno\n@@@nginx\nno\n@@@database\nno\n@@@systemd\nno\n@@@dns\nyes\nbye",
  stderr: "",
  exit_code: 0,
  truncated: false,
};

describe("内置运维技能", () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    useExtremeMcpSelection.setState({ bySession: {} });
  });

  it("市场、会话与请求使用同一检测结果，检测异常后可重试，保留用户的选择", async () => {
    await i18n.changeLanguage("zh-CN");
    vi.spyOn(opsApi, "mcpServerList").mockResolvedValue([]);
    const exec = vi.spyOn(opsApi, "sshExec").mockResolvedValue(valid);
    let api!: McpCapabilityState;
    function Harness({ sessionId }: { sessionId: string | null }) {
      api = useMcpCapabilities({ workspaceId: "demo", serverId: "server", sessionId, connected: Boolean(sessionId) });
      return <McpBuiltinSection serverName="Test" state={api} />;
    }
    const el = document.createElement("div");
    const root = createRoot(el);
    const checkbox = (id: string) => el.querySelector<HTMLInputElement>(`[data-testid="mcp-market-builtin:${id}"] input`)!;
    const refresh = () => act(async () => api.refreshProbe!());
    try {
      await act(async () => root.render(<Harness sessionId="first" />));
      await refresh();
      expect(checkbox("security").checked).toBe(true);
      expect(api.rows.filter((row) => row.kind === "builtin" && row.available).every((row) => row.enabled)).toBe(true);
      expect(api.selectedBuiltins).toEqual(expect.arrayContaining(["cluster", "git", "release", "resources", "timers", "backups", "apps", "latency"]));
      const details = el.querySelector<HTMLButtonElement>('[data-testid="mcp-market-builtin:git"] button')!;
      await act(async () => details.click());
      expect(details.getAttribute("aria-expanded")).toBe("true");
      expect(checkbox("git").checked).toBe(true);
      expect(checkbox("docker").checked).toBe(true);
      for (const id of ["nginx", "database"]) {
        expect(checkbox(id).disabled).toBe(false);
        expect(checkbox(id).checked).toBe(true);
        expect(api.selectedBuiltins).toContain(id);
      }
      expect(el.textContent).toContain("仍可排查容器");
      expect(checkbox("systemd").disabled).toBe(true);
      expect(api.selectedBuiltins).toContain("docker");
      expect(await api.ensureSelection("demo", "server")).toMatchObject({ builtins: api.selectedBuiltins });
      await act(async () => checkbox("docker").click());
      for (const result of [{ ...valid, exit_code: 1 }, { ...valid, truncated: true }, { ...valid, stdout: "@@@docker\nyes" }]) {
        exec.mockResolvedValueOnce(result);
        await refresh();
        expect(api.probeFailed).toBe(true);
        expect(el.textContent).toContain("检测失败");
        expect(api.selectedBuiltins).toContain("files");
        expect(api.selectedBuiltins).toContain("database");
        expect(api.selectedBuiltins).not.toContain("dns");
      }
      await refresh();
      expect(api.probeFailed).toBe(false);
      expect(api.selectedBuiltins).toContain("database");
      expect(checkbox("docker").checked).toBe(false);
      const all = Array.from(el.querySelectorAll("button")).find((button) => button.textContent === "全选可用技能")!;
      await act(async () => all.click());
      expect(checkbox("docker").checked).toBe(true);
      expect(checkbox("systemd").checked).toBe(false);
      await act(async () => root.render(<Harness sessionId="second" />));
      expect(api.selectedBuiltins).toContain("database");
      expect(api.selectedBuiltins).not.toContain("dns");
      await act(async () => root.render(<Harness sessionId={null} />));
      expect(api.probing).toBe(false);
      expect(api.selectedBuiltins).toEqual([]);
    } finally {
      await act(async () => root.unmount());
    }
  });

  it("重连后的检测不受前一次迟到的结果干扰，同一会话复用十分钟", async () => {
    vi.useFakeTimers();
    let old!: (value: typeof valid) => void;
    const exec = vi.spyOn(opsApi, "sshExec").mockReturnValueOnce(new Promise<typeof valid>((resolve) => {
      old = resolve;
    })).mockResolvedValue(valid);
    const root = createRoot(document.createElement("div"));
    let state!: ReturnType<typeof useBuiltinMcpProbe>;
    function Probe({ session }: { session: string }) {
      state = useBuiltinMcpProbe("cache-test", session, true);
      return null;
    }
    try {
      await act(async () => root.render(<Probe session="old" />));
      await act(async () => state.refreshProbe());
      expect(exec).toHaveBeenCalledTimes(1);
      expect(state.probing).toBe(true);
      await act(async () => root.render(<Probe session="new" />));
      await act(async () => old({ ...valid, stdout: "" }));
      expect(state.probe?.sessionId).toBe("new");
      expect(state.probe?.docker).toBe(true);
      await act(async () => root.render(null));
      await act(async () => root.render(<Probe session="new" />));
      expect(exec).toHaveBeenCalledTimes(2);
      await act(async () => { await vi.advanceTimersByTimeAsync(600_000); });
      expect(exec).toHaveBeenCalledTimes(3);
    } finally {
      await act(async () => root.unmount());
    }
  });
});
