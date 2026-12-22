const MODEL_TOKEN_MAP: Record<string, string> = {
  // Acronyms & model series codes
  gpt: "GPT",
  tts: "TTS",
  stt: "STT",
  asr: "ASR",
  ocr: "OCR",
  vl: "VL",
  hd: "HD",
  ai: "AI",
  it: "IT",
  r1: "R1",
  t1: "T1",
  glm: "GLM",
  ernie: "ERNIE",
  hy4: "HY4",
  xl: "XL",
  xxl: "XXL",
  oss: "OSS",
  llm: "LLM",
  sql: "SQL",
  moe: "MoE",
  "4o": "4o",

  // Mixed-case brands & model families
  deepseek: "DeepSeek",
  mimo: "MiMo",
  minimax: "MiniMax",
  openai: "OpenAI",
  openrouter: "OpenRouter",
  opencode: "OpenCode",
  chatgpt: "ChatGPT",
  stepfun: "StepFun",
  codellama: "CodeLlama",
  nvidia: "NVIDIA",
  xai: "xAI",
  bytedance: "ByteDance",
  qwen: "Qwen",
  claude: "Claude",
  gemini: "Gemini",
  gemma: "Gemma",
  llama: "Llama",
  grok: "Grok",
  hunyuan: "Hunyuan",
  doubao: "Doubao",
  kimi: "Kimi",
  mistral: "Mistral",
  codestral: "Codestral",
  devstral: "Devstral",
  ministral: "Ministral",
  mixtral: "Mixtral",
  yi: "Yi",
  baichuan: "Baichuan",
  nemotron: "Nemotron",
  cohere: "Cohere",
  anthropic: "Anthropic",
  google: "Google",
  meta: "Meta",
  alibaba: "Alibaba",
  aliyun: "Aliyun",
  zhipu: "Zhipu",
  moonshot: "Moonshot",
  xiaomi: "Xiaomi",
  perplexity: "Perplexity",
};

function formatModelToken(token: string): string {
  const mapped = MODEL_TOKEN_MAP[token.toLowerCase()];
  if (mapped) {
    return mapped;
  }
  // Format parameter-size tokens such as `70b`, `1.5b`, `a35b`.
  const paramSize = token.match(/^(a?)(\d+(?:\.\d+)?)b$/i);
  if (paramSize) {
    return `${paramSize[1] ? "A" : ""}${paramSize[2]}B`;
  }
  // Preserve intentional mixed casing (e.g., `MiniMax`, `Qwen3`) and uppercase codes (e.g., `M4`).
  if (/[A-Z]/.test(token)) {
    return token;
  }
  return token.replace(/^[a-z]/, (char) => char.toUpperCase());
}

/**
 * Formats a raw model identifier into a readable display label (PascalCase / canonical casing)
 * while preserving structural delimiters (`-`, `/`, `:`, `_`).
 */
export function formatModelName(model?: string | null): string {
  const trimmed = model?.trim() ?? "";
  if (!trimmed) {
    return "";
  }
  return trimmed
    .split(/([-/:\s_]+)/)
    .map((part, index) => (index % 2 === 1 ? part : formatModelToken(part)))
    .join("");
}
