import { describe, expect, it } from "vitest";
import { formatModelName } from "../model-display";

describe("formatModelName", () => {
  it("formats hyphenated model IDs using PascalCase and canonical brand/acronym casing", () => {
    expect(formatModelName("gpt-6.3-astra")).toBe("GPT-6.3-Astra");
    expect(formatModelName("deepseek-flash")).toBe("DeepSeek-Flash");
    expect(formatModelName("mimo-v2.6-pro")).toBe("MiMo-V2.6-Pro");
    expect(formatModelName("MiniMax-M4")).toBe("MiniMax-M4");
    expect(formatModelName("hy4-flash-free")).toBe("HY4-Flash-Free");
    expect(formatModelName("qwen-plus")).toBe("Qwen-Plus");
  });

  it("formats OpenAI audio, reasoning, and dated variants cleanly", () => {
    expect(formatModelName("gpt-4o-mini-tts-2025-03-20")).toBe("GPT-4o-Mini-TTS-2025-03-20");
    expect(formatModelName("gpt-audio-mini")).toBe("GPT-Audio-Mini");
    expect(formatModelName("gpt-4o-transcribe")).toBe("GPT-4o-Transcribe");
    expect(formatModelName("gpt-5.2")).toBe("GPT-5.2");
    expect(formatModelName("gpt-4o-mini-2024-07-18")).toBe("GPT-4o-Mini-2024-07-18");
    expect(formatModelName("gpt-4.1-2025-04-14")).toBe("GPT-4.1-2025-04-14");
  });

  it("preserves delimiters such as slashes, colons, underscores, and parameter suffixes", () => {
    expect(formatModelName("deepseek-ai/deepseek-v4-pro")).toBe("DeepSeek-AI/DeepSeek-V4-Pro");
    expect(formatModelName("test/flash:free")).toBe("Test/Flash:Free");
    expect(formatModelName("llama-3.3-70b-versatile")).toBe("Llama-3.3-70B-Versatile");
    expect(formatModelName("qwen3-coder-480b-a35b-instruct")).toBe("Qwen3-Coder-480B-A35B-Instruct");
    expect(formatModelName("")).toBe("");
    expect(formatModelName("   ")).toBe("");
  });
});
