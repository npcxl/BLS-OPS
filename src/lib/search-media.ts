import type { Lang } from "../i18n/dict";
import type { PageRoute } from "./route";

// Date the new public site first published these two films.
const published = "2026-12-16";
const films = {
  "ops-60": {
    duration: "PT1M",
    zh: ["BLS-OPS 一分钟演示：排查订单导出超时", "从 504 错误查到网关超时设置，检查变更并复测订单导出接口。"],
    en: [
      "BLS-OPS in one minute: diagnosing a 504",
      "Trace an order export timeout to the gateway, review the change and test the export again.",
    ],
  },
  "ops-150": {
    duration: "PT2M30S",
    zh: [
      "BLS-OPS 超能模式实操",
      "选择服务器和模型，引用文件提问，对照日志与终端输出，审批配置变更并验证结果。",
    ],
    en: [
      "BLS-OPS Extreme Mode walkthrough",
      "Choose a server and model, ask about files, inspect logs and terminal output, then review and verify a configuration change.",
    ],
  },
};
type Film = keyof typeof films;

export function searchMedia(origin: string, route: PageRoute, lang: Lang) {
  const image =
    route === "database" ? "feature-database" : route === "ssh-client" ? "feature-terminal" : "ops-s6";
  const ids: Film[] =
    route === "home"
      ? ["ops-60", "ops-150"]
      : route === "ai-ops" || route === "ai-ops-safety"
        ? ["ops-150"]
        : [];
  return {
    image: origin + "/assets/" + image + ".webp",
    videos: ids.map((id) => {
      const [name, description] = films[id][lang];
      return {
        "@type": "VideoObject",
        "@id": origin + "/videos/" + id + ".mp4#" + lang,
        name,
        description,
        inLanguage: "zh-CN",
        thumbnailUrl: origin + "/assets/" + id + ".webp",
        uploadDate: published,
        duration: films[id].duration,
        contentUrl: origin + "/videos/" + id + ".mp4",
        publisher: { "@id": origin + "/#organization" },
      };
    }),
  };
}
