/**
 * 暂存副本的**完整性核验**（服务器侧哈希）。
 *
 * 服务器上不一定有 `sha256sum`：macOS 常见的是 `shasum -a 256`，精简镜像
 * 只有 `openssl`，容器里甚至一个都没有。这里按顺序探测，三种结果分开：
 *
 * * `ok` —— 拿到 64 位十六进制摘要，可以逐字节比对；
 * * `unavailable` —— 服务器没有可用的哈希工具（或输出无法识别）：**只能说
 *   "仅校验了大小"**，不能对外宣称内容一致；
 * * `error` —— 有工具但读不到文件（权限 / I/O / 连接中断）：如实失败，
 *   绝不静默降级成"通过"。
 */
import { i18n } from "@/i18n";
import type { TFunction } from "i18next";

/** 摘要状态：**内容已校验**与**仅大小已校验**必须能区分开。 */
export type IntegrityState = "verified" | "size-only" | "unverified" | "failed";

export type RemoteHashProbe =
  | { status: "ok"; sha256: string }
  | { status: "unavailable"; reason: string }
  | { status: "error"; reason: string };

/** 服务器缺工具时的哨兵：与真实摘要输出不会撞车。 */
export const NO_HASH_TOOL_MARKER = "BLS_NO_HASH_TOOL";

function quote(path: string): string {
  return `'${path.replace(/'/g, `'\\''`)}'`;
}

/**
 * 拼一条"尽量算得出来"的哈希命令。
 *
 * 只用 POSIX 里稳定的三件套；路径一律单引号转义，不把用户路径拼进 shell。
 */
export function remoteHashCommand(path: string): string {
  const target = quote(path);
  return [
    `if command -v sha256sum >/dev/null 2>&1; then sha256sum -- ${target};`,
    `elif command -v shasum >/dev/null 2>&1; then shasum -a 256 -- ${target};`,
    `elif command -v openssl >/dev/null 2>&1; then openssl dgst -sha256 ${target};`,
    `else printf '${NO_HASH_TOOL_MARKER}\\n'; exit 4; fi`,
  ].join(" ");
}

/**
 * 读服务器上某个文件的 SHA-256。
 *
 * 不抛异常：所有失败都折成 `unavailable` / `error`，调用方据此决定是
 * "只标大小已校验"还是"真的失败"。
 */
export async function probeRemoteSha256(
  exec: (
    command: string,
    timeoutMs: number,
  ) => Promise<{ stdout: string; stderr: string; exit_code: number | null }>,
  path: string,
): Promise<RemoteHashProbe> {
  let result: { stdout: string; stderr: string; exit_code: number | null };
  try {
    result = await exec(remoteHashCommand(path), 60_000);
  } catch (cause) {
    // 连接中断 / 超时：没有拿到任何证据，不能当成"校验通过"。
    return {
      status: "error",
      reason: cause instanceof Error ? cause.message : String(cause),
    };
  }

  const stdout = result.stdout.trim();
  const stderr = result.stderr.trim();
  if (stdout.includes(NO_HASH_TOOL_MARKER) || result.exit_code === 4) {
    return {
      status: "unavailable",
      reason: i18n.t("服务器上没有 sha256sum / shasum / openssl，无法校验内容"),
    };
  }
  if (result.exit_code === 127 || /command not found|not found/i.test(stderr)) {
    return { status: "unavailable", reason: stderr || i18n.t("服务器上没有可用的哈希工具") };
  }
  if (result.exit_code !== 0) {
    return {
      status: "error",
      reason: stderr || i18n.t("读取暂存副本失败（退出码 {{code}}）", { code: String(result.exit_code) }),
    };
  }
  const match = /[0-9a-f]{64}/i.exec(stdout);
  if (!match) {
    // 退出码 0 却没有摘要：工具在但输出看不懂 —— 仍然**不能**说内容一致。
    return {
      status: "unavailable",
      reason: i18n.t("服务器哈希输出无法识别，无法校验内容"),
    };
  }
  return { status: "ok", sha256: match[0].toLowerCase() };
}

export interface IntegrityBadge {
  label: string;
  /** 供界面选颜色：内容已校验才用成功色。 */
  tone: "success" | "warning" | "danger" | "muted";
}

/**
 * 一份附件当前的完整性文案。
 *
 * 只有真的比对过内容的 `verified` 才显示"内容已校验"；仅比过字节数的是
 * "仅校验大小"，与"未校验内容"分开，绝不把前者说成后者。
 */
export function describeIntegrity(
  t: TFunction,
  state: IntegrityState | undefined,
): IntegrityBadge | null {
  switch (state) {
    case "verified":
      return { label: t("内容已校验"), tone: "success" };
    case "size-only":
      return { label: t("仅校验大小"), tone: "warning" };
    case "unverified":
      return { label: t("未校验内容"), tone: "muted" };
    case "failed":
      return { label: t("校验失败"), tone: "danger" };
    default:
      return null;
  }
}
