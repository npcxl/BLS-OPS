/**
 * 大附件完整性：流式哈希、上传后比对、发送前复核与各种失败态。
 *
 * 这些用例覆盖的是"不能谎称校验成功"的边界：服务器没哈希工具、读不到文件、
 * 断线、同大小不同内容、换对话、换服务器、本机原文件丢了。
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { opsApi } from "@/api/ops-api";
import { useExtremeStore } from "@/stores/extreme-store";
import { readAttachment } from "../attachments";
import { Sha256Digest, hashSource } from "../attachments/hash";
import {
  NO_HASH_TOOL_MARKER,
  describeIntegrity,
  probeRemoteSha256,
} from "../attachments/integrity";
import {
  stageWorkspaceAttachment,
  verifyStagedAttachment,
} from "../attachments/staging";
import { attachmentSource, dropAttachmentFile } from "../attachments/payload";

const t = ((key: string) => key) as never;

function enter() {
  useExtremeStore.getState().enter("srv-1", "prod", "sess-1", "root@host:22");
  return useExtremeStore.getState().ensureWorkspace()!;
}

/** 参考实现：WebCrypto 的整份摘要（只用于测试对照）。 */
async function digestOf(bytes: Uint8Array): Promise<string> {
  const buffer = bytes.buffer.slice(
    bytes.byteOffset,
    bytes.byteOffset + bytes.byteLength,
  ) as ArrayBuffer;
  const digest = await crypto.subtle.digest("SHA-256", buffer);
  return Array.from(new Uint8Array(digest))
    .map((byte) => byte.toString(16).padStart(2, "0"))
    .join("");
}

function fromBase64(base64: string): Uint8Array {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

interface ServerOptions {
  /** 服务器上的哈希能力。 */
  hash?: "sha256" | "unavailable" | "read-error";
  /** 断线：哈希命令直接抛错。 */
  offline?: boolean;
  /** 写入时篡改前 N 个字节（模拟"同大小不同内容"）。 */
  corrupt?: () => boolean;
  /** 哈希工具命令被调用次数。 */
  hashCalls?: () => number;
}

/** 一台"记住文件内容"的假服务器。 */
function mockServer(options: ServerOptions = {}) {
  const files = new Map<string, Uint8Array>();
  const rmCalls: string[] = [];
  let hashCalls = 0;
  const exec = vi.spyOn(opsApi, "sshExec").mockImplementation(async (_session, command) => {
    if (command.includes("mkdir -p")) {
      const parent = /mkdir -p -- '([^']+)'/.exec(command)?.[1] ?? "";
      return { stdout: `/root/${parent}`, stderr: "", exit_code: 0, truncated: false };
    }
    if (command.includes("rm -rf")) {
      rmCalls.push(command);
      return { stdout: "", stderr: "", exit_code: 0, truncated: false };
    }
    if (command.includes("wc -c")) {
      const path = /test -f '([^']+)'/.exec(command)?.[1] ?? "";
      const entry = files.get(path) ?? files.get(`${path}.part`);
      if (!entry) return { stdout: "", stderr: "No such file", exit_code: 1, truncated: false };
      return { stdout: String(entry.length), stderr: "", exit_code: 0, truncated: false };
    }
    if (command.includes(NO_HASH_TOOL_MARKER) || command.includes("sha256sum")) {
      hashCalls += 1;
      if (options.offline) throw new Error("connection lost");
      if (options.hash === "unavailable") {
        return {
          stdout: `${NO_HASH_TOOL_MARKER}\n`,
          stderr: "",
          exit_code: 4,
          truncated: false,
        };
      }
      if (options.hash === "read-error") {
        return {
          stdout: "",
          stderr: "cat: /root/x: Permission denied",
          exit_code: 1,
          truncated: false,
        };
      }
      const quote = /-- '([^']+)'/.exec(command)?.[1] ?? "";
      const bytes = files.get(quote);
      if (!bytes) return { stdout: "", stderr: "No such file", exit_code: 1, truncated: false };
      return {
        stdout: `${await digestOf(bytes)}  ${quote}`,
        stderr: "",
        exit_code: 0,
        truncated: false,
      };
    }
    return { stdout: "", stderr: "", exit_code: 0, truncated: false };
  });

  const chunk = vi.spyOn(opsApi, "sftpWriteChunk").mockImplementation(
    async (_session, path, offset, base64) => {
      const data = fromBase64(base64);
      if (options.corrupt?.()) data[0] = data[0] ^ 0xff;
      const current = files.get(path) ?? new Uint8Array(0);
      const next = new Uint8Array(Math.max(current.length, offset + data.length));
      next.set(current);
      next.set(data, offset);
      files.set(path, next);
      return offset + data.length;
    },
  );

  const finish = vi.spyOn(opsApi, "sftpStageFinish").mockImplementation(
    async (_session, part, target) => {
      const bytes = files.get(part);
      if (bytes) {
        files.set(target, bytes);
        files.delete(part);
      }
    },
  );

  return {
    files,
    exec,
    chunk,
    finish,
    rmCalls,
    hashCalls: () => hashCalls,
    /** 直接改服务器上的副本（模拟被覆盖）。 */
    replace: (path: string, bytes: Uint8Array) => files.set(path, bytes),
    has: (path: string) => files.has(path),
  };
}

async function attach(id: string, bytes: Uint8Array) {
  const attachment = await readAttachment(new File([bytes], "dist.zip"), { id, t });
  useExtremeStore.getState().setAttachments(() => [attachment]);
  return attachment;
}

beforeEach(() => {
  vi.restoreAllMocks();
  useExtremeStore.getState().exit();
});

describe("流式 SHA-256", () => {
  it("分块喂入与标准 SHA-256 一致（含 55/56/63/64/65 边界）", async () => {
    for (const size of [0, 1, 55, 56, 63, 64, 65, 200]) {
      const bytes = new Uint8Array(size);
      for (let i = 0; i < size; i += 1) bytes[i] = (i * 7) % 256;
      const digest = new Sha256Digest();
      // 故意用与内部 64 字节块不对齐的切片顺序。
      for (let offset = 0; offset < bytes.length; offset += 13) {
        digest.update(bytes.subarray(offset, Math.min(bytes.length, offset + 13)));
      }
      expect(digest.hex()).toBe(await digestOf(bytes));
    }
  });

  it("大文件按块读取：17 MiB 多块，内存里不出现整份内容", async () => {
    const size = 17 * 1024 * 1024;
    const bytes = new Uint8Array(size);
    for (let i = 0; i < size; i += 1) bytes[i] = (i * 31) % 251;
    let reads = 0;
    const lengths: number[] = [];
    const result = await hashSource({
      total: size,
      read: async (offset, length) => {
        reads += 1;
        lengths.push(length);
        return bytes.subarray(offset, Math.min(size, offset + length));
      },
    });
    expect(result.sha256).toBe(await digestOf(bytes));
    expect(result.bytes).toBe(size);
    // 多块：至少 17 次；每次请求都不超过 1 MiB。
    expect(reads).toBeGreaterThan(1);
    expect(Math.max(...lengths)).toBeLessThanOrEqual(1024 * 1024);
  });

  it("同大小不同内容的摘要不同", async () => {
    const a = new Uint8Array(2048).fill(0x41);
    const b = new Uint8Array(2048).fill(0x42);
    const hashA = await hashSource({ total: a.length, read: async (o, l) => a.subarray(o, o + l) });
    const hashB = await hashSource({ total: b.length, read: async (o, l) => b.subarray(o, o + l) });
    expect(hashA.sha256).not.toBe(hashB.sha256);
  });
});

describe("上传后与服务器副本比对", () => {
  it("内容一致 → 内容已校验，并记录字节数与绑定服务器", async () => {
    const workspaceId = enter();
    const attachment = await attach("att-ok", new Uint8Array(4096).fill(7));
    const server = mockServer();

    const staged = await stageWorkspaceAttachment({
      workspaceId,
      serverId: "srv-1",
      sessionId: "sess-1",
      attachment,
    });

    expect(staged.uploadState).toBe("uploaded");
    expect(staged.integrity).toBe("verified");
    expect(staged.stagedBytes).toBe(4096);
    expect(staged.integritySha256).toMatch(/^[0-9a-f]{64}$/);
    expect(staged.integrityServerId).toBe("srv-1");
    expect(server.hashCalls()).toBeGreaterThan(0);
    // 界面文案必须区分"内容已校验"和"仅校验大小"。
    expect(describeIntegrity(t, staged.integrity)?.label).toBe("内容已校验");
    expect(describeIntegrity(t, "size-only")?.label).toBe("仅校验大小");
  });

  it("服务器没有哈希工具 → 只标「仅校验大小」，不宣称内容一致", async () => {
    const workspaceId = enter();
    const attachment = await attach("att-nohash", new Uint8Array(2048).fill(3));
    mockServer({ hash: "unavailable" });

    const staged = await stageWorkspaceAttachment({
      workspaceId,
      serverId: "srv-1",
      sessionId: "sess-1",
      attachment,
    });

    // 上传本身照样完成（只校验大小是已知限制，不是失败）。
    expect(staged.uploadState).toBe("uploaded");
    expect(staged.remotePath).toBeTruthy();
    expect(staged.integrity).toBe("size-only");
    expect(staged.remoteError).toBeUndefined();
    expect(describeIntegrity(t, staged.integrity)?.label).toBe("仅校验大小");
  });

  it("同大小不同内容 → 校验失败，不留下「可用的」remotePath", async () => {
    const workspaceId = enter();
    const attachment = await attach("att-corrupt", new Uint8Array(2048).fill(9));
    let first = true;
    const server = mockServer({ corrupt: () => first && ((first = false), true) });

    const staged = await stageWorkspaceAttachment({
      workspaceId,
      serverId: "srv-1",
      sessionId: "sess-1",
      attachment,
    });

    expect(staged.remotePath).toBeUndefined();
    expect(staged.uploadState).toBe("local");
    expect(staged.integrity).toBe("failed");
    expect(staged.remoteError).toMatch(/verification failed|校验失败/i);
    // 失败要清掉这次写下的副本目录。
    expect(server.rmCalls.length).toBeGreaterThan(0);
  });

  it("服务器读不到副本（权限 / I/O）→ 如实失败，不降级成通过", async () => {
    const workspaceId = enter();
    const attachment = await attach("att-denied", new Uint8Array(1024).fill(1));
    mockServer({ hash: "read-error" });

    const staged = await stageWorkspaceAttachment({
      workspaceId,
      serverId: "srv-1",
      sessionId: "sess-1",
      attachment,
    });

    expect(staged.uploadState).toBe("local");
    expect(staged.integrity).toBe("failed");
    expect(staged.remoteError).toMatch(/Permission denied/);
  });

  it("核验期间断线 → 失败并保留真实错误", async () => {
    const workspaceId = enter();
    const attachment = await attach("att-offline", new Uint8Array(1024).fill(2));
    mockServer({ offline: true });

    const staged = await stageWorkspaceAttachment({
      workspaceId,
      serverId: "srv-1",
      sessionId: "sess-1",
      attachment,
    });

    expect(staged.uploadState).toBe("local");
    expect(staged.integrity).toBe("failed");
    expect(staged.remoteError).toMatch(/connection lost/);
  });

  it("重试成功后以最新一次为准，旧失败不覆盖新结果", async () => {
    const workspaceId = enter();
    const attachment = await attach("att-retry", new Uint8Array(1536).fill(5));
    let corrupt = true;
    mockServer({ corrupt: () => corrupt });

    const first = await stageWorkspaceAttachment({
      workspaceId,
      serverId: "srv-1",
      sessionId: "sess-1",
      attachment,
    });
    expect(first.integrity).toBe("failed");

    corrupt = false;
    const live = useExtremeStore.getState().attachments[0];
    const second = await stageWorkspaceAttachment({
      workspaceId,
      serverId: "srv-1",
      sessionId: "sess-1",
      attachment: live,
    });

    expect(second.integrity).toBe("verified");
    const stored = useExtremeStore.getState().attachments[0];
    expect(stored.integrity).toBe("verified");
    expect(stored.remoteError).toBeUndefined();
  });
});

describe("校验结果绑定正确的对话与服务器", () => {
  it("上传期间切到另一条对话：结论写回发起的那条", async () => {
    const wsA = enter();
    const attachment = await attach("att-bg", new Uint8Array(1024).fill(4));
    mockServer();
    useExtremeStore.getState().addWorkspace([]);
    const wsB = useExtremeStore.getState().workspaceId!;
    expect(wsB).not.toBe(wsA);

    const staged = await stageWorkspaceAttachment({
      workspaceId: wsA,
      serverId: "srv-1",
      sessionId: "sess-1",
      attachment,
    });
    expect(staged.integrity).toBe("verified");

    useExtremeStore.getState().openWorkspace(wsA);
    expect(useExtremeStore.getState().attachments[0].integrity).toBe("verified");
    useExtremeStore.getState().openWorkspace(wsB);
    expect(useExtremeStore.getState().attachments).toHaveLength(0);
  });

  it("换了一台服务器后不复用旧结论", async () => {
    const workspaceId = enter();
    const attachment = await attach("att-server", new Uint8Array(1024).fill(6));
    mockServer();
    const staged = await stageWorkspaceAttachment({
      workspaceId,
      serverId: "srv-1",
      sessionId: "sess-1",
      attachment,
    });

    const verdict = await verifyStagedAttachment("sess-2", staged, {
      workspaceId,
      serverId: "srv-2",
    });
    expect(verdict.ok).toBe(false);
    expect(verdict.integrity).toBe("failed");
    expect(verdict.reason).toMatch(/different server|另一台服务器/i);
  });
});

describe("发送前复核", () => {
  it("内容仍一致 → verified；服务器副本被同大小内容替换 → 失败", async () => {
    const workspaceId = enter();
    const attachment = await attach("att-send", new Uint8Array(1024).fill(8));
    const server = mockServer();
    const staged = await stageWorkspaceAttachment({
      workspaceId,
      serverId: "srv-1",
      sessionId: "sess-1",
      attachment,
    });

    const good = await verifyStagedAttachment("sess-1", staged, {
      workspaceId,
      serverId: "srv-1",
    });
    expect(good).toMatchObject({ ok: true, integrity: "verified" });

    server.replace(staged.stagedPath!, new Uint8Array(1024).fill(0xab));
    const bad = await verifyStagedAttachment("sess-1", staged, {
      workspaceId,
      serverId: "srv-1",
    });
    expect(bad.ok).toBe(false);
    expect(bad.integrity).toBe("failed");

    // 校验失败要立刻反映到附件上，不能继续顶着"内容已校验"。
    expect(useExtremeStore.getState().attachments[0].integrity).toBe("failed");
  });

  it("暂存路径属于别的附件 → 拒绝", async () => {
    const workspaceId = enter();
    const item = {
      id: "att-mine",
      name: "dist.zip",
      size: 10,
      state: "ready" as const,
      staged: true,
      stagedBytes: 10,
      stagedPath: `/root/.bls-ops/staging/${workspaceId}/att-other/dist.zip`,
    };
    mockServer();
    const verdict = await verifyStagedAttachment("sess-1", item, { workspaceId });
    expect(verdict.ok).toBe(false);
    expect(verdict.reason).toMatch(/does not belong|身份不匹配/i);
  });

  it("本机原文件不可用且没有摘要 → 只到「仅校验大小」，不说内容一致", async () => {
    const workspaceId = enter();
    const item = {
      id: "att-lost",
      name: "dist.zip",
      size: 512,
      state: "ready" as const,
      binary: true,
      staged: true,
      stagedPath: `/root/.bls-ops/staging/${workspaceId}/att-lost/dist.zip`,
      stagedBytes: 512,
      uploadState: "uploaded" as const,
    };
    const server = mockServer();
    server.replace(item.stagedPath, new Uint8Array(512).fill(1));

    const verdict = await verifyStagedAttachment("sess-1", item, {
      workspaceId,
      serverId: "srv-1",
    });
    expect(verdict.ok).toBe(true);
    expect(verdict.integrity).toBe("size-only");
    expect(attachmentSource(item)).toBeNull();
  });

  it("服务器副本被删 → 失败并说明原因", async () => {
    const workspaceId = enter();
    const item = {
      id: "att-gone",
      name: "dist.zip",
      size: 512,
      state: "ready" as const,
      staged: true,
      stagedPath: `/root/.bls-ops/staging/${workspaceId}/att-gone/dist.zip`,
      stagedBytes: 512,
    };
    mockServer();
    const verdict = await verifyStagedAttachment("sess-1", item, { workspaceId });
    expect(verdict.ok).toBe(false);
    expect(verdict.integrity).toBe("failed");
  });

  it("没有本地句柄时不把「路径存在」说成内容一致", async () => {
    const workspaceId = enter();
    // 超过 INLINE_BINARY_MAX：store 里不留 base64，丢掉句柄才是真的没有原文。
    const attachment = await attach("att-nohandle", new Uint8Array(1536 * 1024).fill(3));
    const server = mockServer();
    const staged = await stageWorkspaceAttachment({
      workspaceId,
      serverId: "srv-1",
      sessionId: "sess-1",
      attachment,
    });
    dropAttachmentFile("att-nohandle");
    expect(attachmentSource(staged)).toBeNull();

    const verdict = await verifyStagedAttachment("sess-1", { ...staged, integritySha256: undefined }, {
      workspaceId,
      serverId: "srv-1",
    });
    // 有上传记录的摘要 → 仍可比对内容；这里故意抹掉摘要，只能到字节数。
    expect(verdict.integrity).toBe("size-only");
    expect(server.has(staged.stagedPath!)).toBe(true);
  });
});

describe("服务器哈希探测", () => {
  it("三种工具都缺 → unavailable（不是成功）", async () => {
    const probe = await probeRemoteSha256(
      async () => ({ stdout: `${NO_HASH_TOOL_MARKER}\n`, stderr: "", exit_code: 4 }),
      "/root/x",
    );
    expect(probe.status).toBe("unavailable");
  });

  it("退出码非 0 且有 stderr → error", async () => {
    const probe = await probeRemoteSha256(
      async () => ({ stdout: "", stderr: "open: Permission denied", exit_code: 1 }),
      "/root/x",
    );
    expect(probe.status).toBe("error");
    expect(probe.status === "error" && probe.reason).toMatch(/Permission denied/);
  });

  it("连接直接抛错 → error，不当成「没有工具」", async () => {
    const probe = await probeRemoteSha256(async () => {
      throw new Error("channel closed");
    }, "/root/x");
    expect(probe.status).toBe("error");
    expect(probe.status === "error" && probe.reason).toMatch(/channel closed/);
  });
});
