import type { GitGrantSuggestion } from "@/api/types/git-grants";
import { gitGrantUrl } from "@/workbench/git-grant-url";
import { memoryDraft } from "./local-actions/intent";

// Route only on the user's instruction. A preceding reply can suggest
// non-secret fields for review, never authorize saving them.
export function requestsGitGrant(text: string) {
  const instruction = text
    .replace(/\x60{3}[\s\S]*?(?:\x60{3}|$)|“[^”]*”|「[^」]*」|"[^"]*"/g, " ")
    .replace(/[，,；;]\s*(?:不要|不用|禁止|别)(?:允许|开启|启用)?(?:推送|push)[。！! ]*$/i, "");
  if (memoryDraft(text)) return false;
  if (/不要|别再?|不用|不想|取消|怎么|如何|为什么|解释|示例|教程|do not|don't|how to/i.test(instruction))
    return false;
  return (
    /添加|加入|存到|保存|录入|导入|绑定|配置|新增|登记|add\b|save\b|register\b/i.test(instruction) &&
    /git(?:hub|lab)?/i.test(instruction) &&
    /密钥|秘钥|私钥|公钥|令牌|授权|凭据|ssh|\bkeys?\b|credentials?|tokens?/i.test(instruction) &&
    /设置|本机|客户端|settings|\bwork\b/i.test(instruction) &&
    !/(?:添加到|上传到|配置到|加入到?)\s*(?:github|gitlab|gitee)\s*(?:的)?(?:账户|账号|仓库|设置)/i.test(instruction)
  );
}

const sshRepo = /git@[a-z\d.-]+:[\w.-]+(?:\/[\w.-]+)+\/?(?=$|[\s，。；、)\x60])/gi;
const httpsRepo = /https:\/\/[a-z\d.-]+(?::\d+)?\/[\w.-]+(?:\/[\w.-]+)+\/?(?=$|[\s，。；、)\x60])/gi;
const keyPath = /\/(?:[\w.-]+\/)+\.ssh\/[\w.-]+(?=$|[\s，。；、)\x60])/g;

// An earlier answer may also contain links to deployment pages or docs.
// Only infer a suffixless URL there when it looks like a repository.
function repoLinks(source: string, fromReply: boolean) {
  return [...source.matchAll(httpsRepo)].flatMap(({ 0: url, index }) => {
    if (/\.git\/?$/i.test(url)) return [url];
    if (/^https:\/\/(?:github\.com|gitee\.com|bitbucket\.org)\//i.test(url)) {
      return /^https:\/\/[^/]+\/[^/]+\/[^/]+\/?$/i.test(url) ? [url] : [];
    }
    if (!fromReply || /^https:\/\/(?:gitlab\.com|git\.|gitlab\.)/i.test(url)) return [url];
    const prefix = source.slice(Math.max(0, index - 30), index);
    return /(?:仓库|repository|repo|git clone)[^\n。]{0,16}$/i.test(prefix) ? [url] : [];
  });
}

export function gitGrantSuggestion(serverId: string, text: string, lastReply: string): GitGrantSuggestion {
  const candidates = (source: string, fromReply = false) => ({
    repos: [...(source.match(sshRepo) ?? []), ...repoLinks(source, fromReply)],
    paths: [...new Set(source.match(keyPath) ?? [])].filter(
      (path) => !/(?:\.pub|\/(?:authorized_keys|known_hosts|config))$/i.test(path) && !path.includes("/../"),
    ),
  });
  const own = candidates(text);
  const refer = /这个|该|这把|刚才|上面|当前|上述|它|这份|this|above|that/i.test(text);
  const previous = candidates(refer ? lastReply : "", true);
  const repos = own.repos.length ? own.repos : previous.repos;
  const paths = own.paths.length ? own.paths : previous.paths;
  const ssh =
    !/\bhttps\b(?!:\/\/)|令牌|\btoken\b/i.test(text) &&
    (/ssh|私钥|公钥/i.test(text) || paths.length > 0 || repos.some((repo) => repo.startsWith("git@")));
  const urls = [...new Set(repos.map(repo => gitGrantUrl(repo, ssh)))];
  const repository = urls.length === 1 && ssh === urls[0].startsWith("git@") ? urls[0] : "";
  return { serverId, repository, ssh, sshKeyPath: ssh && paths.length === 1 ? paths[0] : "" };
}
