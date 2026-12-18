import { Layers } from "@/components/icons";
import { presetFor } from "./ai-provider-presets";

// Lobe Icons, MIT. Only the checked-in SVGs are bundled. No remote image
// requests and no interpretation of markup from a provider's model catalog.
const images = import.meta.glob("../assets/ai-logos/*.svg", {
  eager: true, query: "?url", import: "default",
}) as Record<string, string>;

const brands: Record<string, string> = {
  qwen: "bailian-color", deepseek: "deepseek-color", doubao: "doubao-color",
  glm: "zhipu-color", kimi: "kimi-color", mimo: "xiaomimimo", minimax: "minimax-color",
  tokenhub: "tencentcloud-color", hunyuan: "hunyuan-color", qianfan: "baiducloud-color",
  stepfun: "stepfun-color", siliconflow: "siliconcloud-color", "openai-gpt": "openai",
  claude: "claude-color", gemini: "gemini-color", openrouter: "openrouter-color",
  opencode: "opencode", groq: "groq",
};

const families: [RegExp, string][] = [
  [/^qwen/, "qwen-color"], [/^deepseek/, "deepseek-color"], [/^glm/, "zhipu-color"],
  [/^kimi/, "kimi-color"], [/^mimo/, "xiaomimimo"], [/^minimax/, "minimax-color"],
  [/^doubao/, "doubao-color"], [/^(hunyuan|hy\d)/, "hunyuan-color"], [/^ernie/, "wenxin-color"],
  [/^step-/, "stepfun-color"], [/^(gpt-|o[134](-|$))/, "openai"], [/^claude/, "claude-color"],
  [/^gemini/, "gemini-color"], [/^gemma/, "gemma-color"], [/^grok/, "grok"],
  [/^llama/, "meta-color"], [/^(nemotron|nvidia)/, "nvidia-color"], [/^lfm/, "liquid"],
  [/^(mistral|ministral|codestral|devstral)/, "mistral-color"],
];

export function AiBrand({ providerId, baseUrl, model, size = 26 }: {
  providerId?: string; baseUrl?: string; model?: string; size?: number;
}) {
  const id = providerId ?? presetFor(baseUrl)?.id;
  const name = model?.toLowerCase().split("/").pop();
  const family = name && families.find(([pattern]) => pattern.test(name))?.[1];
  const logo = family || (id && brands[id]);
  const image = logo && images["../assets/ai-logos/" + logo + ".svg"];
  return (
    <span aria-hidden="true" data-ai-brand={logo || "custom"} style={{ width: size, height: size, borderRadius: Math.round(size * .28) }}
      className="inline-flex shrink-0 items-center justify-center overflow-hidden bg-white text-slate-600 shadow-[0_0_0_1px_rgb(0_0_0/0.055),0_1px_2px_rgb(0_0_0/0.04)]">
      {image ? <img src={image} alt="" draggable={false} className="size-[73%] object-contain" />
        : <Layers size={Math.round(size * .65)} />}
    </span>
  );
}
