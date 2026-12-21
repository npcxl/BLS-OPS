// Only client capabilities belong here. Enforcement and tool schemas live in Rust.
export function scenarioContext(request: string, en: boolean) {
  const hints = [en
    ? "Work mode displays verified links and individual inline paths. Keep each path separate."
    : "Work 模式可打开已核实的链接和路径。每个路径单独使用行内代码。"];
  if (/自动化|定时|计划任务|静态站|部署|发布|automation|schedul|deploy|cron/i.test(request)) {
    hints.push(en
      ? "Work automations support scheduled static site deployments and read-only checks. Respect explicitly requested schedulers. A request for code alone does not authorize scheduling."
      : "Work 自动化支持定时静态站点发布和只读巡检。尊重明确指定的调度方式。只要代码时不创建任务。");
  }
  if (/设置|凭据|密钥|授权|settings|credentials?|git\s*(?:key|grant|auth)/i.test(request)) {
    hints.push(en
      ? "Work settings and Git grants are local. Use Settings → Git keys for repository credentials. Never request secrets in chat."
      : "Work 设置和 Git 授权保存在本机。仓库凭据通过设置中的 Git 密钥管理，不能向对话索取密钥。");
  }
  return hints;
}
