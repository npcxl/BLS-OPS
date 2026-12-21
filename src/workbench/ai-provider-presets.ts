import { freeSourceFor } from "@/stores/free-models";

export type ProviderSetup = {
  source: { id: string; name: string; baseUrl: string };
  model: string;
};

export interface ProviderPreset {
  id: string;
  name: string;
  base_url: string;
  models: string[];
  keywords?: string;
  domestic?: boolean;
}

// Only the first ID is preselected. No preset is a connection until the
// user explicitly saves a key. Keep account-specific IDs and limits editable.
const domestic: ProviderPreset[] = [
  {
    id: "qwen", name: "阿里云百炼", keywords: "阿里 通义千问 千问 Qwen DashScope Bailian Alibaba",
    base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
    models: ["qwen-plus", "qwen-flash", "qwen-max", "qwen3.7-plus", "qwen3.8-flash", "qwen4-max",
      "deepseek-v4-pro-0813", "deepseek-v4.1-flash-1214", "kimi-k3.1-pro", "glm-5.4",
      "MiniMax/MiniMax-M4", "MiniMax/MiniMax-M3.1-Flash", "mimo-v2.6-pro-ultraspeed", "stepfun/step-5"],
  },
  {
    id: "deepseek", name: "DeepSeek", keywords: "深度求索", base_url: "https://api.deepseek.com/v1",
    models: ["deepseek-flash", "deepseek-v4-pro", "deepseek-v4-flash"],
  },
  {
    id: "doubao", name: "火山方舟 · 豆包", keywords: "字节跳动 Doubao Volcengine",
    base_url: "https://ark.cn-beijing.volces.com/api/v3",
    models: ["doubao-seed-2-1-pro-260915", "doubao-seed-2-1-lite-260915", "doubao-seed-2-2-turbo-261215"],
  },
  {
    id: "glm", name: "智谱 GLM", keywords: "清言 BigModel", base_url: "https://open.bigmodel.cn/api/paas/v4",
    models: ["glm-5.4", "glm-5.3", "glm-5.3-flash", "glm-5.3-flashx"],
  },
  {
    id: "kimi", name: "月之暗面 Kimi", keywords: "Moonshot", base_url: "https://api.moonshot.cn/v1",
    models: ["kimi-k3.1-pro", "kimi-k3.1-pro-highspeed"],
  },
  {
    id: "mimo", name: "小米 MiMo", keywords: "Xiaomi", base_url: "https://api.xiaomimimo.com/v1",
    models: ["mimo-v2.6-pro", "mimo-v2.5-pro", "mimo-v2.5"],
  },
  {
    id: "minimax", name: "MiniMax", keywords: "稀宇科技 海螺", base_url: "https://api.minimax.cn/v1",
    models: ["MiniMax-M4", "MiniMax-M4-Highspeed", "MiniMax-M3.1-Flash", "MiniMax-M3"],
  },
  {
    id: "tokenhub", name: "腾讯 TokenHub", keywords: "腾讯云 混元 Hunyuan Tencent",
    base_url: "https://tokenhub.tencentmaas.com/v1", models: ["hy4-flash", "hy4", "hy3"],
  },
  {
    id: "hunyuan", name: "腾讯混元", keywords: "腾讯云 Hunyuan Tencent",
    base_url: "https://api.hunyuan.cloud.tencent.com/v1",
    models: ["hunyuan-turbos-latest", "hunyuan-t1-latest", "hunyuan-turbo", "hunyuan-lite"],
  },
  {
    id: "qianfan", name: "百度千帆", keywords: "文心一言 文心 ERNIE Baidu Qianfan",
    base_url: "https://qianfan.baidubce.com/v2", models: ["ernie-5.0", "ernie-4.5-turbo-128k", "deepseek-v3"],
  },
  {
    id: "stepfun", name: "阶跃星辰", keywords: "StepFun", base_url: "https://api.stepfun.com/v1",
    models: ["step-3.5-flash", "step-3.7-flash"],
  },
  {
    id: "siliconflow", name: "硅基流动", keywords: "SiliconFlow", base_url: "https://api.siliconflow.cn/v1",
    models: ["deepseek-ai/DeepSeek-V4-Flash", "deepseek-ai/DeepSeek-V4-Pro", "Qwen/Qwen3-Coder-480B-A35B-Instruct"],
  },
];

export const MODEL_PRESETS: ProviderPreset[] = [
  ...domestic.map((p) => ({ ...p, domestic: true })),
  { id: "openai-gpt", name: "OpenAI", base_url: "https://api.openai.com/v1",
    models: ["gpt-6.2-sol", "gpt-6.1-terra", "gpt-6-luna"] },
  { id: "claude", name: "Anthropic Claude", base_url: "https://api.anthropic.com/v1",
    models: ["claude-sonnet-5-5", "claude-opus-5-5", "claude-haiku-5-5"] },
  { id: "gemini", name: "Gemini", base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
    models: ["gemini-4-hydrogen", "gemini-4-neon"] },
  { id: "openrouter", name: "OpenRouter", base_url: "https://openrouter.ai/api/v1",
    models: ["deepseek/deepseek-v4-pro", "deepseek/deepseek-v4.1-flash-1214"] },
  { id: "opencode", name: "OpenCode", base_url: "https://opencode.ai/inference/openai/v1", models: [] },
  { id: "groq", name: "Groq", base_url: "https://api.groq.com/openai/v1",
    models: ["llama-3.3-70b-versatile", "llama-3.1-8b-instant"] },
];

export function presetFor(baseUrl?: string) {
  const url = baseUrl?.trim().replace(/\/+$/, "");
  if (!url) return;
  if (url === "https://api.deepseek.com") return MODEL_PRESETS.find((p) => p.id === "deepseek");
  return MODEL_PRESETS.find((p) => p.base_url === url);
}

export function setupFor(preset: ProviderPreset, name: string, freeIds: string[] = []): ProviderSetup | undefined {
  const model = preset.models[0] ?? freeIds[0];
  if (!model) return;
  const source = freeSourceFor(preset.base_url) ?? { id: preset.id, name, baseUrl: preset.base_url };
  return { source, model };
}

export function matchesProvider(name: string, baseUrl: string | undefined, query: string, models?: string[]) {
  const needle = query.toLowerCase().trim();
  if (!needle) return true;
  const preset = presetFor(baseUrl);
  return [name, baseUrl, preset?.id, preset?.name, preset?.keywords]
    .some((s) => s?.toLowerCase().includes(needle)) ||
    (models ?? preset?.models ?? []).some((id) => id.toLowerCase().includes(needle));
}
