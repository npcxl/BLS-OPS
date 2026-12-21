// Only complete a repository address. Let the existing validator reject
// credentials, query strings, relative paths and unsupported transports.
export function gitGrantUrl(value: string, ssh: boolean): string {
  const raw = value.trim();
  const https = /^https:\/\/([a-z0-9.-]+)(:\d+)?\/([\w.~/-]+)$/i.exec(raw);
  const scp = /^git@([a-z0-9.-]+):([\w./-]+)$/i.exec(raw);
  const host = https?.[1] ?? scp?.[1];
  const path = (https?.[3] ?? scp?.[2])?.replace(/\/+$/, "");
  if (!host || !path || path.split("/").some(part => !part || part === "." || part === "..")) return raw;
  // An explicit HTTPS port does not identify the SSH service.
  const port = https?.[2] === ":443" ? "" : https?.[2] ?? "";
  if (ssh && port) return raw;
  const repo = /\.git$/i.test(path) ? path : path + ".git";
  return ssh ? `git@${host}:${repo}` : `https://${host.toLowerCase()}${port}/${repo}`;
}
