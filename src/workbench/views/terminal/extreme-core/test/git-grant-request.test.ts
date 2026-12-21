import { expect, it } from "vitest";
import { gitGrantSuggestion, requestsGitGrant } from "../git-grant-request";

it("only routes explicit local Git settings requests", () => {
  for (const text of [
    "帮我把这个密钥添加到设置的git密钥里面。",
    "Save this key to Git settings",
    "把 Git 凭据保存到本机",
    "把这个 Git 密钥添加到设置，不要推送",
  ]) {
    expect(requestsGitGrant(text)).toBe(true);
  }
  for (const text of [
    "帮我添加公钥到 GitHub",
    "添加到 GitHub 设置的 SSH 密钥",
    "查看 Git 密钥",
    "添加记忆：部署前先添加 Git 密钥到设置",
    "不要添加 Git 密钥到设置",
    "如何添加 Git 密钥到设置？",
    "分析“添加到 Git 密钥设置”",
  ]) {
    expect(requestsGitGrant(text)).toBe(false);
  }
});

it("recognizes a web URL without a suffix and uses the requested authorization method", () => {
  const web = "https://github.com/npcxl/opsweb";
  const sshUrl = "git@github.com:npcxl/opsweb.git";
  expect(gitGrantSuggestion("a", "添加 SSH 密钥 " + web, "")).toMatchObject({ ssh: true, repository: sshUrl });
  expect(gitGrantSuggestion("a", "添加 HTTPS 令牌 " + web, "")).toMatchObject({ ssh: false, repository: web + ".git" });
  expect(gitGrantSuggestion("a", "保存这个 Git 密钥", web + "/ " + sshUrl)).toMatchObject({ repository: sshUrl });
  expect(gitGrantSuggestion("a", "保存这个 Git 密钥", web + "/issues/1 https://example.org/docs/page")).toMatchObject({
    repository: "",
  });
});

it("leaves conflicting or unrelated candidates empty and never guesses a private key from a public file", () => {
  const old = "git@host:team/first.git git@host:team/second.git /home/me/.ssh/id_a /home/me/.ssh/id_b";
  expect(gitGrantSuggestion("a", "保存这个 Git 密钥", old)).toEqual({
    serverId: "a",
    ssh: true,
    repository: "",
    sshKeyPath: "",
  });
  expect(gitGrantSuggestion("a", "保存这个 Git 密钥", "/root/.ssh/id_rsa.pub /root/.ssh/known_hosts")).toMatchObject({
    sshKeyPath: "",
  });
  expect(gitGrantSuggestion("a", "新建 Git 授权", "git@host:team/old.git /root/.ssh/id_rsa")).toMatchObject({
    repository: "",
    sshKeyPath: "",
  });
  expect(gitGrantSuggestion("a", "保存这个 Git 密钥 /root/.ssh/demo git@host:team/new.git", old)).toMatchObject({
    repository: "git@host:team/new.git",
    sshKeyPath: "/root/.ssh/demo",
  });
});
