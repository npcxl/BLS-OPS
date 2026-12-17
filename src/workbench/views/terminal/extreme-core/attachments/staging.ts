/**
 * 附件暂存：用户加入本地文件后，**平台后台**把它写到任务绑定服务器的
 * 专属目录，按附件 id 隔离同名文件（`dist.zip` 换一次就是另一份）。
 *
 * 目录形状：`$HOME/.bls-ops/staging/<workspaceId>/<attachmentId>/<原始路径>`
 * - workspaceId 隔离对话；attachmentId 隔离同名的多次上传；
 * - 只写这份**副本**，不碰线上文件、站点备份或用户引用的远程原文件；
 * - 发送时只用这里**核验过**的路径，缺包就报错，绝不拿历史同名包顶替。
 *
 * # 一个传输服务
 *
 * 自动暂存、附件面板重试、手动上传、聊天发送与队列派发都走
 * [`stageWorkspaceAttachment`]。它按 `workspaceId + serverId + attachmentId`
 * 去重：同一份附件在**同一台服务器**上只会有一个在飞的上传；重连换了
 * sessionId 不会复用旧连接上的 Promise；切换到别的服务器则根本不会命中。
 *
 * # 大文件不进 React 状态
 *
 * 内容从 [`attachmentSource`] 按块读，逐块写入（1 MiB/块），内存里最多一个
 * 块。进度写回 store 的 `remoteProgress`，不把字节本身放进去。
 */
import { opsApi } from "@/api/ops-api";
import { i18n } from "@/i18n";
import { useExtremeStore, type ExtremeAttachment } from "@/stores/extreme-store";
import { attachmentSource, dropAttachmentFile } from "./payload";
import { bytesToBase64 } from "./payload";
import { Sha256Digest, hashSource } from "./hash";
import { probeRemoteSha256, type IntegrityState } from "./integrity";

/** 每块 1 MiB：IPC base64 约 1.4 MB，进度也足够细。 */
const CHUNK_BYTES = 1024 * 1024;

/** 同一附件在同一服务器上的在飞上传（重连后 sessionId 变了不复用）。 */
const pending = new Map<string, { sessionId: string; promise: Promise<ExtremeAttachment> }>();
/**
 * 上传代次：同一附件重试时，旧的一次可能晚于新的完成。只有**最新一次**
 * 允许写回 store，旧结果只用于清理它自己写下的半截文件。
 */
const generations = new Map<string, number>();

function quote(path: string): string {
  return `'${path.replace(/'/g, `'\\''`)}'`;
}

function transferKey(workspaceId: string, serverId: string | null, attachmentId: string): string {
  return `${workspaceId}\u0000${serverId ?? ""}\u0000${attachmentId}`;
}

/** 该附件在这台服务器上的暂存目录（不含文件名）。 */
export function stagingDir(workspaceId: string, attachmentId: string): string {
  if (![workspaceId, attachmentId].every((id) => /^[a-zA-Z0-9_-]+$/.test(id))) {
    throw new Error(i18n.t("无效的暂存目录标识"));
  }
  return `.bls-ops/staging/${workspaceId}/${attachmentId}`;
}

/** 附件里保留的相对路径（目录上传时是 `web/dist/index.html`）。 */
function relativePath(attachment: ExtremeAttachment): string {
  const raw = attachment.path || attachment.name;
  const parts = raw.replace(/\\/g, "/").split("/");
  if (parts.some((part) => !part || part === "." || part === ".." || part.includes("\0"))) {
    throw new Error(i18n.t("无效的附件相对路径"));
  }
  return parts.join("/");
}

/**
 * 路径是否**属于这份附件的平台暂存目录**。
 *
 * 发送前核验必须证明"服务器上这份还是本附件那一份"：同名文件在站点目录、
 * 在别的附件目录里都不算。这里只认 `<home>/.bls-ops/staging/<ws>/<id>/…`。
 */
function ownsStagedPath(workspaceId: string, attachmentId: string, path: string): boolean {
  let dir: string;
  try {
    dir = stagingDir(workspaceId, attachmentId);
  } catch {
    return false;
  }
  return path.includes(`/${dir}/`);
}

/** 内容核验失败：与传输失败分开，界面要能显示"校验失败"而不是"上传失败"。 */
class StagingIntegrityError extends Error {}

/** 服务器侧哈希探测（统一走当前这次连接）。 */
function remoteHasher(sessionId: string) {
  return (command: string, timeoutMs: number) => opsApi.sshExec(sessionId, command, timeoutMs);
}

/** 这条附件现在还在原来那条对话里吗（用户可能已经删掉它）。 */
function stillOwned(workspaceId: string, attachmentId: string): boolean {
  const state = useExtremeStore.getState();
  const items =
    state.workspaceId === workspaceId
      ? state.attachments
      : state.workspaces.find((entry) => entry.id === workspaceId)?.context?.attachments ?? [];
  return items.some((item) => item.id === attachmentId);
}

/** 写回**发起时那条对话**（切到 B 时不能把 A 的结果写进 B 的镜像）。 */
function patchAttachment(
  workspaceId: string,
  attachmentId: string,
  patch: (item: ExtremeAttachment) => ExtremeAttachment,
): void {
  useExtremeStore.getState().setAttachmentsIn(workspaceId, (items) =>
    items.map((item) => (item.id === attachmentId ? patch(item) : item)),
  );
}

async function removeRemoteDir(sessionId: string, workspaceId: string, attachmentId: string): Promise<void> {
  let dir: string;
  try {
    dir = stagingDir(workspaceId, attachmentId);
  } catch {
    return;
  }
  await opsApi
    .sshExec(sessionId, `cd "$HOME" && rm -rf -- ${quote(dir)}`, 15_000)
    .catch(() => undefined);
}

export interface StageInput {
  workspaceId: string;
  /** 服务器配置 id（身份）；`null` = 这条对话未关联服务器。 */
  serverId: string | null;
  /** 当前这次 SSH 连接（重连会变，只用于传输本身）。 */
  sessionId: string;
  attachment: ExtremeAttachment;
  /** 被更新的上传取代时不再写回（内部用）。 */
  generation?: number;
}

/**
 * 上传一份附件并**回读核验**。
 *
 * 返回核验过的绝对路径；任何一步失败都抛出，由调用方把附件标成 failed。
 */
async function stageAttachment(input: StageInput, generation: number): Promise<StagedCopy> {
  const { workspaceId, serverId, sessionId, attachment } = input;
  const dir = stagingDir(workspaceId, attachment.id);
  const relative = relativePath(attachment);
  const parent = relative.includes("/") ? `${dir}/${relative.slice(0, relative.lastIndexOf("/"))}` : dir;
  const baseName = relative.slice(relative.lastIndexOf("/") + 1);

  const source = attachmentSource(attachment);
  if (!source) {
    throw new Error(
      i18n.t("本机附件内容不可用（应用重启或文件已被删除）：请重新选择文件"),
    );
  }

  const mkdir = await opsApi.sshExec(
    sessionId,
    `umask 077 && cd "$HOME" && mkdir -p -- ${quote(parent)} && cd -- ${quote(parent)} && pwd -P`,
    15_000,
  );
  const absolute = mkdir.stdout.trim();
  if (mkdir.exit_code !== 0 || !absolute.startsWith("/") || !absolute.endsWith(`/${parent}`)) {
    throw new Error(mkdir.stderr.trim() || i18n.t("创建暂存目录失败"));
  }
  const target = `${absolute}/${baseName}`;
  // `.part` 与目标同目录：写完再原子改名，失败不会留下"看起来完整"的半截包。
  const part = `${target}.part`;

  /*
   * 边传边算：每块写完就喂进哈希。这样算的是**真正发出去的字节**，
   * 而且任何时刻内存里只有一块 —— 多大文件都不会整份读进前端。
   */
  const digest = new Sha256Digest();
  let written = 0;
  for (let offset = 0; offset < source.total; offset += CHUNK_BYTES) {
    if (generation !== generations.get(transferKey(workspaceId, serverId, attachment.id))) {
      throw new Error(i18n.t("这次上传已被新的上传取代"));
    }
    const chunk = await source.read(offset, CHUNK_BYTES);
    if (chunk.length === 0) break;
    written = await opsApi.sftpWriteChunk(sessionId, part, offset, bytesToBase64(chunk));
    digest.update(chunk);
    const percent = source.total === 0 ? 100 : Math.min(99, Math.round((written / source.total) * 100));
    if (generation === generations.get(transferKey(workspaceId, serverId, attachment.id))) {
      patchAttachment(workspaceId, attachment.id, (item) => ({
        ...item,
        uploadState: "uploading",
        remoteProgress: percent,
        remoteError: undefined,
      }));
    }
  }
  if (written !== source.total) {
    throw new Error(
      i18n.t("上传未完成：已写 {{written}} / {{total}} 字节", {
        written,
        total: source.total,
      }),
    );
  }
  const localSha256 = digest.hex();

  await opsApi.sftpStageFinish(sessionId, part, target);

  /*
   * 回读核验：只有真正在服务器上、字节数对得上，才把路径交给模型。
   *
   * 文本附件写的是**解码后的字符串**，字节长度和本地文件大小不一定相同
   * （BOM / CRLF / 非法 UTF-8 都会变），所以统一按 `attachmentSource.total`
   * （也就是真正写上去的字节数）比较，而不是 `attachment.size`。
   */
  const probe = await opsApi.sshExec(
    sessionId,
    `test -f ${quote(target)} && wc -c < ${quote(target)}`,
    15_000,
  );
  const size = probe.stdout.trim();
  if (probe.exit_code !== 0 || !/^\d+$/.test(size) || Number(size) !== source.total) {
    throw new Error(i18n.t("暂存文件回读失败：服务器文件大小不匹配"));
  }

  /*
   * 内容核验：字节数相同也可能是传串了内容（同名包互换就是这种事故），
   * 所以整份比一次 SHA-256 —— 本地按块算、服务器自己算，谁都不把大文件
   * 读进前端。
   *
   * 三种结果必须分开：
   * - 一致 → `verified`（内容已校验）；
   * - 服务器没有哈希工具 / 输出无法识别 → `size-only`，**明确标成只校验了
   *   大小**，不阻断上传；
   * - 读失败（权限 / I/O / 断线）→ 真的失败，绝不静默当作通过。
   */
  let integrity: Extract<IntegrityState, "verified" | "size-only"> = "size-only";
  const remote = await probeRemoteSha256(remoteHasher(sessionId), target);
  if (remote.status === "ok") {
    if (remote.sha256 !== localSha256) {
      throw new StagingIntegrityError(i18n.t("暂存文件校验失败：服务器内容与本地不一致"));
    }
    integrity = "verified";
  } else if (remote.status === "error") {
    throw new StagingIntegrityError(
      i18n.t("暂存文件校验失败：{{reason}}", { reason: remote.reason }),
    );
  }

  return {
    target,
    bytes: source.total,
    sha256: localSha256,
    integrity,
  };
}

/** 一次成功暂存的产物：路径 + 这次核验的结论。 */
interface StagedCopy {
  target: string;
  bytes: number;
  sha256: string;
  integrity: "verified" | "size-only";
}

/**
 * 暂存一份附件（幂等）。
 *
 * 同一 `workspaceId + serverId + attachmentId` 的并发调用共享同一个 Promise；
 * 重连换了 `sessionId` 则重新开始 —— 旧连接上的 Promise 只会失败，不会把
 * "成功"写到新连接上。
 */
export function stageWorkspaceAttachment(
  input: StageInput,
): Promise<ExtremeAttachment> {
  const { workspaceId, serverId, sessionId, attachment } = input;
  const key = transferKey(workspaceId, serverId, attachment.id);
  const existing = pending.get(key);
  if (existing && existing.sessionId === sessionId) return existing.promise;

  const generation = (generations.get(key) ?? 0) + 1;
  generations.set(key, generation);
  const patch = (value: Partial<ExtremeAttachment>) => {
    // 只有最新一次上传、且附件仍在原对话里才写回。
    if (generation !== generations.get(key)) return { ...attachment, ...value };
    if (stillOwned(workspaceId, attachment.id)) {
      patchAttachment(workspaceId, attachment.id, (item) => ({ ...item, ...value }));
    }
    return { ...attachment, ...value };
  };
  patch({
    uploadState: "uploading",
    remoteProgress: 0,
    remoteError: undefined,
    // 新的一次上传要重新核验：旧结论 / 旧摘要不能留给这次用。
    integrity: undefined,
    integritySha256: undefined,
    integrityCheckedAt: undefined,
    stagedBytes: undefined,
  });

  const promise = stageAttachment({ ...input, generation }, generation)
    .then((copy: StagedCopy) => {
      // 上传期间附件被删：副本已经没有归属，顺手清掉，别在服务器上留垃圾。
      if (!stillOwned(workspaceId, attachment.id)) {
        void removeRemoteDir(sessionId, workspaceId, attachment.id);
        return {
          ...attachment,
          remotePath: copy.target,
          uploadState: "uploaded" as const,
          staged: true,
          stagedBytes: copy.bytes,
          integrity: copy.integrity,
          integritySha256: copy.sha256,
          integrityServerId: serverId,
          integrityCheckedAt: Date.now(),
        };
      }
      return patch({
        remotePath: copy.target,
        stagedPath: copy.target,
        uploadState: "uploaded",
        staged: true,
        stagedCleaned: false,
        remoteProgress: undefined,
        remoteError: undefined,
        remoteServerId: serverId,
        stagedBytes: copy.bytes,
        integrity: copy.integrity,
        integritySha256: copy.sha256,
        integrityServerId: serverId,
        integrityCheckedAt: Date.now(),
      });
    })
    .catch((cause: unknown) => {
      const reason = cause instanceof Error ? cause.message : String(cause);
      if (generation === generations.get(key)) {
        void removeRemoteDir(sessionId, workspaceId, attachment.id);
      }
      return patch({
        remotePath: undefined,
        uploadState: "local",
        staged: false,
        remoteProgress: undefined,
        remoteServerId: undefined,
        remoteError: reason,
        // 只有"真的做过内容核验并且失败"才标 failed；目录创建失败之类不是校验问题。
        integrity: cause instanceof StagingIntegrityError ? "failed" : undefined,
        integritySha256: undefined,
        integrityCheckedAt: Date.now(),
        stagedBytes: undefined,
      });
    })
    .finally(() => {
      // 只有自己这一代还在位时才移除：新一次上传已经替换了 map 项。
      if (pending.get(key)?.sessionId === sessionId && generation === generations.get(key)) {
        pending.delete(key);
      }
    });
  pending.set(key, { sessionId, promise });
  return promise;
}

/** 这份附件是否有在飞的上传（清空 / 删除 / 切任务前的统一判断）。 */
export function isAttachmentUploading(workspaceId: string, attachmentId: string): boolean {
  const prefix = `${workspaceId}\u0000`;
  const suffix = `\u0000${attachmentId}`;
  for (const key of pending.keys()) {
    if (key.startsWith(prefix) && key.endsWith(suffix)) return true;
  }
  return false;
}

/** 这条对话里是否还有任何在飞的上传（清空对话前必须等它结束）。 */
export function hasActiveTransfers(workspaceId: string): boolean {
  const prefix = `${workspaceId}\u0000`;
  for (const key of pending.keys()) {
    if (key.startsWith(prefix)) return true;
  }
  return false;
}

/** 发送前核验的结论：`ok` 决定能不能直接发，`integrity` 决定怎么显示。 */
export interface StagedVerification {
  ok: boolean;
  integrity: IntegrityState;
  sha256?: string;
  reason?: string;
}

/**
 * 发送前核对暂存副本**仍然属于本次附件**。
 *
 * 检查三层，缺一层就不算通过：
 * 1. **身份**：路径必须在 `<home>/.bls-ops/staging/<workspaceId>/<attachmentId>/`
 *    下 —— 同名文件放在站点目录、别的附件目录里都不算这份；
 * 2. **字节数**：以**上传时记录的字节数**为准（重启后没有本机原文件也照样能比对）；
 * 3. **内容**：有摘要就重新读一次服务器副本比对；服务器没有哈希工具时返回
 *    `size-only`，调用方必须按"仅校验大小"显示，绝不能当成内容一致。
 *
 * 本机原文件不可用时**只**做前两层：路径存在 + 字节数一致不等于内容一致。
 */
export async function verifyStagedAttachment(
  sessionId: string,
  item: ExtremeAttachment,
  options: { workspaceId?: string | null; serverId?: string | null } = {},
): Promise<StagedVerification> {
  const path = item.stagedPath ?? item.remotePath;
  if (!path) {
    return { ok: false, integrity: "failed", reason: i18n.t("没有暂存副本路径") };
  }
  if (options.workspaceId && !ownsStagedPath(options.workspaceId, item.id, path)) {
    return {
      ok: false,
      integrity: "failed",
      reason: i18n.t("暂存路径与附件身份不匹配，请重新上传"),
    };
  }
  const owner = item.integrityServerId ?? item.remoteServerId;
  if (options.serverId && owner && owner !== options.serverId) {
    return {
      ok: false,
      integrity: "failed",
      reason: i18n.t("暂存副本在另一台服务器上，请重新上传"),
    };
  }

  let remoteSize: number;
  try {
    const probe = await opsApi.sshExec(
      sessionId,
      `test -f ${quote(path)} && wc -c < ${quote(path)}`,
      15_000,
    );
    if (probe.exit_code !== 0) {
      return failedVerification(
        options.workspaceId ?? null,
        item,
        i18n.t("服务器上找不到这份暂存副本"),
      );
    }
    const size = probe.stdout.trim();
    if (!/^\d+$/.test(size)) {
      return failedVerification(
        options.workspaceId ?? null,
        item,
        i18n.t("暂存副本字节数无法读取"),
      );
    }
    remoteSize = Number(size);
  } catch (cause) {
    return failedVerification(
      options.workspaceId ?? null,
      item,
      cause instanceof Error ? cause.message : String(cause),
    );
  }

  const source = attachmentSource(item);
  /*
   * 期望字节数优先用上传时记录的 `stagedBytes`：它才是真正写上去的字节数
   * （文本附件按 UTF-8 编码后可能和 `size` 不同），且重启后仍然可用。
   */
  const expected = item.stagedBytes ?? source?.total ?? (item.binary ? item.size : undefined);
  if (expected === undefined) {
    return {
      ok: true,
      integrity: "unverified",
      reason: i18n.t("没有可核对的字节数：只能确认路径存在"),
    };
  }
  if (remoteSize !== expected) {
    return failedVerification(
      options.workspaceId ?? null,
      item,
      i18n.t("暂存文件回读失败：服务器文件大小不匹配"),
    );
  }

  const localSha = item.integritySha256 ?? (source ? (await hashSource(source)).sha256 : null);
  if (localSha) {
    const remote = await probeRemoteSha256(remoteHasher(sessionId), path);
    if (remote.status === "ok") {
      if (remote.sha256 !== localSha) {
        return failedVerification(
          options.workspaceId ?? null,
          item,
          i18n.t("暂存文件校验失败：服务器内容与本地不一致"),
        );
      }
      recordIntegrity(options.workspaceId ?? null, item, remoteSize, localSha, "verified", options.serverId ?? null);
      return { ok: true, integrity: "verified", sha256: localSha };
    }
    if (remote.status === "error") {
      return failedVerification(
        options.workspaceId ?? null,
        item,
        i18n.t("暂存文件校验失败：{{reason}}", { reason: remote.reason }),
      );
    }
    // 服务器没有哈希工具：如实降级成"仅校验大小"，不宣称内容一致。
    recordIntegrity(options.workspaceId ?? null, item, remoteSize, localSha, "size-only", options.serverId ?? null);
    return { ok: true, integrity: "size-only", sha256: localSha };
  }
  /*
   * 没有摘要、也没有本机原文：只能确认"字节数还是我们写上去的那个数"。
   * 这就是 `size-only` —— 不能因为历史上标过 verified 就继续沿用。
   */
  return { ok: true, integrity: "size-only" };
}

/**
 * 核验失败也写回 store：不能上传时说"内容已校验"，之后副本被改坏还一直
 * 顶着那个绿色结论。保留 `integritySha256`，下次还能再比一次。
 */
function failedVerification(
  workspaceId: string | null,
  item: ExtremeAttachment,
  reason: string,
): StagedVerification {
  if (workspaceId && stillOwned(workspaceId, item.id)) {
    patchAttachment(workspaceId, item.id, (entry) => ({
      ...entry,
      integrity: "failed",
      integrityCheckedAt: Date.now(),
    }));
  }
  return { ok: false, integrity: "failed", reason };
}

/** 把核验结论写回**附件所属那条对话**（后台对话也不能丢）。 */
function recordIntegrity(
  workspaceId: string | null,
  item: ExtremeAttachment,
  bytes: number,
  sha256: string,
  integrity: Extract<IntegrityState, "verified" | "size-only">,
  serverId: string | null,
): void {
  if (!workspaceId || !stillOwned(workspaceId, item.id)) return;
  patchAttachment(workspaceId, item.id, (entry) => ({
    ...entry,
    stagedBytes: entry.stagedBytes ?? bytes,
    integrity,
    integritySha256: sha256,
    integrityServerId: serverId ?? entry.integrityServerId ?? entry.remoteServerId,
    integrityCheckedAt: Date.now(),
  }));
}

/**
 * 删除平台创建的暂存副本。
 *
 * **只删** `.bls-ops/staging/<workspaceId>/<attachmentId>/…` 下、且
 * `remotePath` 与预期完全对得上的那一份：
 * - 线上文件、站点备份、用户引用的远程原文件都不在删除范围内；
 * - 失败时保留 `remotePath` 与错误，调用方可以重试。
 */
export async function removeStagedAttachment(input: {
  sessionId: string;
  workspaceId: string;
  serverId: string | null;
  item: ExtremeAttachment;
}): Promise<void> {
  const { sessionId, workspaceId, serverId, item } = input;
  // 只认 `stagedPath`：`remotePath` 部署后指向线上目标，删它就是删站点文件。
  const remotePath = item.stagedPath;
  if (!item.staged || !remotePath) {
    // 不是平台副本：绝不删。
    throw new Error(i18n.t("这份附件不是 Work 模式的暂存副本，未删除"));
  }
  let relative: string;
  try {
    relative = `${stagingDir(workspaceId, item.id)}/${relativePath(item)}`;
  } catch {
    throw new Error(i18n.t("暂存路径不合法，未删除"));
  }
  if (!remotePath.endsWith(`/${relative}`)) {
    throw new Error(i18n.t("暂存路径与附件身份不匹配，未删除"));
  }
  const home = remotePath.slice(0, remotePath.length - relative.length - 1);
  if (!home.startsWith("/")) {
    throw new Error(i18n.t("暂存路径不合法，未删除"));
  }
  // 目录级删除：同名多文件（文件夹上传）一次清干净，且范围只在这份附件内。
  const dir = stagingDir(workspaceId, item.id);
  const result = await opsApi.sshExec(
    sessionId,
    `cd "$HOME" && test "$(pwd -P)" = ${quote(home)} && rm -rf -- ${quote(dir)}`,
    30_000,
  );
  if (result.exit_code !== 0) {
    throw new Error(result.stderr.trim() || i18n.t("清理暂存附件失败"));
  }
  useExtremeStore.getState().setAttachmentsIn(workspaceId, (items) =>
    items.map((entry) => {
      if (entry.id !== item.id || entry.stagedPath !== item.stagedPath) return entry;
      /*
       * 已部署的附件：线上目标仍然有效，只是暂存副本没了 —— 不能把
       * `uploadState` 改成 cleaned 让模型以为文件不在了。
       */
      if (entry.uploadState === "deployed" || entry.remotePath !== entry.stagedPath) {
        return {
          ...entry,
          staged: false,
          stagedPath: undefined,
          stagedCleaned: true,
          remoteProgress: undefined,
          remoteServerId: serverId,
          remoteError: undefined,
        };
      }
      return {
        ...entry,
        uploadState: "cleaned",
        stagedCleaned: true,
        remotePath: undefined,
        stagedPath: undefined,
        remoteProgress: undefined,
        staged: false,
        remoteServerId: serverId,
        remoteError: undefined,
      };
    }),
  );
  dropAttachmentFile(item.id);
}
