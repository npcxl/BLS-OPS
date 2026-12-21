import { useI18n } from "../i18n";
import { routePath } from "../lib/route";
import { ArrowUpRightIcon, KeyRoundIcon, ShieldCheckIcon, CommandIcon } from "./icons";

export function SecuritySection() {
  const { lang } = useI18n(),
    cn = lang === "zh";
  const items = [
    {
      Icon: KeyRoundIcon,
      title: cn ? "本地凭据" : "Local credentials",
      body: cn
        ? "密码、私钥口令和 API 密钥交给系统凭据管理器保存。"
        : "Passwords, key passphrases and API keys stay in the system credential store.",
    },
    {
      Icon: CommandIcon,
      title: cn ? "模型与数据" : "Model access",
      body: cn
        ? "标准工作台直接连接服务器。超能模式会把任务所需的对话和工具结果发给你配置的模型。"
        : "Standard tools connect directly. Extreme Mode sends relevant messages and tool results to your chosen model.",
    },
    {
      Icon: ShieldCheckIcon,
      title: cn ? "执行权限" : "Execution permissions",
      body: cn
        ? "可选只读、按需确认或完全访问。在按需确认模式下，先审阅变更目标和影响，再决定是否执行。"
        : "Choose read-only, ask or full access. In ask mode, review the target and impact of changes before approving them.",
    },
  ];
  return (
    <section className="section security" id="security">
      <div className="container">
        <div className="split">
          <div>
            <span className="section-kicker">{cn ? "数据安全" : "Security"}</span>
            <h2>{cn ? "由你决定 AI 能做什么" : "You decide what AI can do"}</h2>
          </div>
          <a className="inline-link" href={routePath(lang, "ai-ops-safety")}>
            {cn ? "了解权限设置" : "Review permissions"}
            <ArrowUpRightIcon width={16} />
          </a>
        </div>
        <div className="principles">
          {items.map(({ Icon, title, body }) => (
            <article key={title}>
              <Icon width={27} height={27} />
              <h3>{title}</h3>
              <p>{body}</p>
            </article>
          ))}
        </div>
      </div>
    </section>
  );
}
