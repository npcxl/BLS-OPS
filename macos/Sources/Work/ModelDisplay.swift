import Foundation

// Mirror model-display.ts for presentation. Requests always use the original ID.
enum ModelDisplay {
  private static let names = [
    "gpt": "GPT",
    "tts": "TTS",
    "stt": "STT",
    "asr": "ASR",
    "ocr": "OCR",
    "vl": "VL",
    "hd": "HD",
    "ai": "AI",
    "it": "IT",
    "r1": "R1",
    "t1": "T1",
    "glm": "GLM",
    "ernie": "ERNIE",
    "hy4": "HY4",
    "xl": "XL",
    "xxl": "XXL",
    "oss": "OSS",
    "llm": "LLM",
    "sql": "SQL",
    "moe": "MoE",
    "4o": "4o",
    "deepseek": "DeepSeek",
    "mimo": "MiMo",
    "minimax": "MiniMax",
    "openai": "OpenAI",
    "openrouter": "OpenRouter",
    "opencode": "OpenCode",
    "chatgpt": "ChatGPT",
    "stepfun": "StepFun",
    "codellama": "CodeLlama",
    "nvidia": "NVIDIA",
    "xai": "xAI",
    "bytedance": "ByteDance",
    "qwen": "Qwen",
    "claude": "Claude",
    "gemini": "Gemini",
    "gemma": "Gemma",
    "llama": "Llama",
    "grok": "Grok",
    "hunyuan": "Hunyuan",
    "doubao": "Doubao",
    "kimi": "Kimi",
    "mistral": "Mistral",
    "codestral": "Codestral",
    "devstral": "Devstral",
    "ministral": "Ministral",
    "mixtral": "Mixtral",
    "yi": "Yi",
    "baichuan": "Baichuan",
    "nemotron": "Nemotron",
    "cohere": "Cohere",
    "anthropic": "Anthropic",
    "google": "Google",
    "meta": "Meta",
    "alibaba": "Alibaba",
    "aliyun": "Aliyun",
    "zhipu": "Zhipu",
    "moonshot": "Moonshot",
    "xiaomi": "Xiaomi",
    "perplexity": "Perplexity",
  ]
  static func name(_ value: String) -> String {
    let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
    return trimmed.replacing(/[^\/:\s_-]+/) { match in
      let part = String(match.output)
      if let canonical = names[part.lowercased()] { return canonical }
      if part.lowercased().wholeMatch(of: /a?\d+(?:\.\d+)?b/) != nil { return part.uppercased() }
      if part.contains(where: \.isUppercase) { return part }
      return part.prefix(1).uppercased() + part.dropFirst()
    }
  }
}
