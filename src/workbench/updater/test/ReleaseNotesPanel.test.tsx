import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { resetUpdaterStore, setUpdaterClient, useUpdaterStore } from "@/stores/updater-store";
import { useDomainStore } from "@/stores/domain-store";
import { useActivityStore } from "@/stores/activity-store";
import { useSessionStore } from "@/stores/session-store";
import { ReleaseNotesPanel } from "../ReleaseNotesPanel";
import { developmentReleaseNotes, localizedReleaseNotes } from "../localized-release-notes";

const mocks = vi.hoisted(() => ({ read: vi.fn(), dev: false }));
vi.mock("@/api/release-notes", () => ({ readLatestReleaseNotes: mocks.read }));
vi.mock("@/lib/updater/updater-client", async original => ({
  ...await original<typeof import("@/lib/updater/updater-client")>(), isDevRuntime: () => mocks.dev,
}));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
const bilingual = "## 中文\n### 连接\n- 中文说明\n\n## English\n### Connections\n- English notes";
let holder: HTMLDivElement;
let root: Root;
const render = async () => { await act(async () => root.render(<ReleaseNotesPanel />)); };
const button = (text: string) => Array.from(holder.querySelectorAll("button")).find(item => item.textContent?.trim() === text);

beforeEach(async () => {
  mocks.dev = false; mocks.read.mockReset(); resetUpdaterStore();
  useUpdaterStore.setState({ currentVersion: "1.0.0" });
  useDomainStore.setState({ appInfo: null });
  useActivityStore.setState({ tickets: {} });
  useSessionStore.setState({ sessions: {}, challenge: null });
  await i18n.changeLanguage("en");
  holder = document.body.appendChild(document.createElement("div")); root = createRoot(holder);
});
afterEach(async () => { await act(async () => root.unmount()); holder.remove(); });

describe("release notes", () => {
  it("shows only the selected language from latest GitHub metadata", async () => {
    mocks.read.mockResolvedValue({ version: "1.0.1", date: null, notes: bilingual });
    await render();
    expect(holder.textContent).toContain("English notes");
    expect(holder.textContent).not.toContain("中文说明");
    expect(holder.textContent).toContain("v1.0.1");
    expect(holder.textContent).not.toContain("v0.1.17");
    await act(async () => i18n.changeLanguage("zh-CN"));
    expect(holder.textContent).toContain("中文说明");
    expect(holder.textContent).not.toContain("English notes");
  });
  it("uses local bilingual notes in development without requesting GitHub", async () => {
    mocks.dev = true; await render();
    const [zh, en] = developmentReleaseNotes.split(/^## English\s*$/m);
    const title = (section: string) => section.match(/^### (.+)$/m)?.[1]?.trim();
    expect(title(en)).toBeTruthy();
    expect(title(zh)).toBeTruthy();
    expect(holder.textContent).toContain(title(en));
    expect(holder.textContent).not.toContain(title(zh));
    await act(async () => i18n.changeLanguage("zh-CN"));
    expect(holder.textContent).toContain(title(zh));
    expect(holder.textContent).not.toContain(title(en));
    expect(holder.textContent).toContain("v1.0.0");
    expect(mocks.read).not.toHaveBeenCalled();
  });
  it("shows a retryable error without inventing release notes offline", async () => {
    mocks.read.mockRejectedValue(new Error("offline")); await render();
    expect(holder.textContent).toContain("Could not read release notes");
    expect(holder.querySelector(".release-notes-body")).toBeNull();
    expect(button("Retry")).toBeDefined();
  });
  it("keeps update installation behind the checked release", async () => {
    const release = { version: "1.0.1", currentVersion: "1.0.0", date: null, notes: bilingual };
    const download = vi.fn().mockResolvedValue(undefined);
    setUpdaterClient({ check: vi.fn(), download, install: vi.fn().mockResolvedValue(undefined), relaunch: vi.fn() });
    useUpdaterStore.setState({ release, phase: "available" });
    await render();
    expect(mocks.read).not.toHaveBeenCalled();
    await act(async () => button("Download and install")!.click());
    expect(download).toHaveBeenCalledOnce();
  });
  it("renders remote markdown as text and supports old single-language releases", async () => {
    mocks.read.mockResolvedValue({ version: "1.0.1", date: null, notes: "## Changes\n<script>unsafe</script>" });
    await render();
    expect(holder.querySelector("script")).toBeNull();
    expect(holder.textContent).toContain("<script>unsafe</script>");
    expect(localizedReleaseNotes("Old release", "zh-CN")).toBe("Old release");
  });
});
