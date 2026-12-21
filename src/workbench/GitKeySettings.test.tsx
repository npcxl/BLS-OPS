import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { i18n } from "@/i18n";
import { opsApi } from "@/api/ops-api";
import type { GitGrant } from "@/api/types/git-grants";
import { useDomainStore } from "@/stores/domain-store";
import { GitKeySettings, GrantForm } from "./GitKeySettings";
import { gitGrantUrl } from "./git-grant-url";

const grant: GitGrant = {
  id: "1", serverId: "server", repository: "https://git.example.org/team/repo.git",
  username: "gituser", endpoint: ["host", 22, "ops", "fp"], valid: true, allowPush: false,
};
const saved = useDomainStore.getState();
const language = i18n.language;
let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18n.changeLanguage("zh-CN");
  useDomainStore.setState({ servers: [{
    id: "server", name: "prod", host: "host", username: "ops", port: 22,
    environment: "unspecified", status: "connected", favorite: false, tags: [], created_at: 0, updated_at: 0,
  }] });
  container = document.body.appendChild(document.createElement("div"));
  root = createRoot(container);
  vi.spyOn(opsApi, "listGitGrants").mockResolvedValue([grant]);
});
afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useDomainStore.setState(saved);
  await i18n.changeLanguage(language);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function click(text: string) {
  const button = Array.from(document.querySelectorAll("button")).find(b => b.textContent?.trim() === text);
  expect(button, text).toBeTruthy();
  await act(async () => button!.click());
}

it("tests only the selected grant, explains offline SSH, and confirms removal", async () => {
  const test = vi.spyOn(opsApi, "testGitGrant").mockRejectedValueOnce("git_offline").mockResolvedValue(undefined);
  const remove = vi.spyOn(opsApi, "deleteGitGrant").mockResolvedValue(undefined);
  await act(async () => root.render(<GitKeySettings />));
  expect(container.textContent).toContain("仅拉取");
  await click("测试连接");
  expect(test).toHaveBeenCalledWith(grant.id);
  expect(container.textContent).toContain("请先连接已授权的 SSH 账号");
  await click("测试连接");
  expect(container.textContent).toContain("未验证推送权限");
  await act(async () => container.querySelector<HTMLButtonElement>('button[aria-label="移除授权"]')!.click());
  expect(remove).not.toHaveBeenCalled();
  await click("移除授权");
  expect(remove).toHaveBeenCalledWith(grant.id);
});

it("adds a grant only to the chosen server with push off by default", async () => {
  vi.mocked(opsApi.listGitGrants).mockResolvedValue([]);
  const save = vi.spyOn(opsApi, "saveGitGrant").mockResolvedValue(undefined);
  await act(async () => root.render(<GitKeySettings />));
  await click("添加 Git 密钥");
  await act(async () => document.querySelector<HTMLButtonElement>("#git-server")!.click());
  await act(async () => document.querySelector<HTMLElement>('[role="option"]')!.click());
  const form = document.querySelector<HTMLFormElement>("#git-grant-form")!;
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
  const inputs = form.querySelectorAll<HTMLInputElement>("input");
  for (const [i, value] of [grant.repository, grant.username, "sample"].entries()) {
    setter.call(inputs[i], value);
    await act(async () => { inputs[i].dispatchEvent(new Event("input", { bubbles: true })); });
  }
  await act(async () => { form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })); });
  expect(save).toHaveBeenCalledWith(expect.objectContaining({ serverId: "server", repository: grant.repository, allowPush: false, token: "sample" }));
});

it.each([
  ["https://github.com/npcxl/opsweb", true, "git@github.com:npcxl/opsweb.git"],
  ["git@host:group/team/project.git/", true, "git@host:group/team/project.git"],
  ["git@host:team/project", false, "https://host/team/project.git"],
  [" https://host:8443/team/project/ ", false, "https://host:8443/team/project.git"],
  ["https://host/team/project.git", false, "https://host/team/project.git"],
] as const)("normalizes %s once", (raw, ssh, expected) => {
  expect(gitGrantUrl(raw, ssh)).toBe(expected);
  expect(gitGrantUrl(expected, ssh)).toBe(expected);
});

it("keeps ambiguous addresses for the backend to reject", () => {
  for (const url of ["https://host:8443/a/b", "https://host/a/..", "https://host/a/b?x=1", "https://user@host/a/b"]) {
    expect(gitGrantUrl(url, true)).toBe(url);
  }
});

it("accepts a pasted GitHub page in SSH mode and keeps the repo across mode switches", async () => {
  const save = vi.spyOn(opsApi, "saveGitGrant").mockResolvedValue(undefined);
  const suggestion = { serverId: "server", ssh: true, sshKeyPath: "/root/.ssh/id_ed25519", repository: "" };
  await act(async () => root.render(<GrantForm suggestion={suggestion} onSaved={vi.fn()} onClose={vi.fn()} />));
  const form = document.querySelector<HTMLFormElement>("#git-grant-form")!;
  const input = form.querySelector<HTMLInputElement>("input")!;
  const paste = async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "https://github.com/npcxl/opsweb");
    await act(async () => { input.dispatchEvent(new Event("input", { bubbles: true })); });
  };
  await paste();
  await act(async () => { input.dispatchEvent(new FocusEvent("focusout", { bubbles: true })); });
  expect(input.value).toBe("git@github.com:npcxl/opsweb.git");
  await click("HTTPS 令牌");
  expect(input.value).toBe("https://github.com/npcxl/opsweb.git");
  await click("服务器 SSH 密钥");
  expect(input.value).toBe("git@github.com:npcxl/opsweb.git");
  await paste();
  await act(async () => { form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })); });
  expect(save).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    repository: "git@github.com:npcxl/opsweb.git", sshKeyPath: suggestion.sshKeyPath, username: "git",
  }));
  expect(form.querySelector('[role="alert"]')).toBeNull();
});

it("does not fill existing tokens and requires explicit push access", async () => {
  const save = vi.spyOn(opsApi, "saveGitGrant").mockResolvedValue(undefined);
  await act(async () => root.render(<GitKeySettings />));
  await click("更新密钥");
  const form = document.querySelector<HTMLFormElement>("#git-grant-form")!;
  const token = form.querySelector<HTMLInputElement>('input[type="password"]')!;
  expect(token.value).toBe("");
  const push = form.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
  expect(push.checked).toBe(false);
  await act(async () => push.click());
  token.value = "sample";
  await act(async () => { form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })); });
  expect(save).toHaveBeenCalledWith({ id: grant.id, repository: grant.repository, serverId: grant.serverId, username: grant.username, allowPush: true, token: "sample" });
  expect(document.body.textContent).not.toContain("sample");
});

it("does not test invalid bindings or expose raw errors", async () => {
  vi.mocked(opsApi.listGitGrants).mockResolvedValue([{ ...grant, valid: false }]);
  await i18n.changeLanguage("en");
  await act(async () => root.render(<GitKeySettings />));
  expect(container.textContent).toContain("server identity");
  expect(Array.from(container.querySelectorAll("button")).find(b => b.textContent?.trim() === "Test connection")?.disabled).toBe(true);
});
