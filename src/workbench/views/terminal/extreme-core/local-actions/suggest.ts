import { opsApi } from "@/api/ops-api";
import type { Field } from "./settings";
import type { Edit } from "./intent";

// The model may only point to a public setting/option pair for review.
// The prompt contains no stored values, paths, provider IDs, tool names,
// server identities, earlier turns or attachments.
function publicFields(fields: Field[]) {
  return fields.filter(
    (f) =>
      !f.input &&
      !f.protected &&
      !f.id.includes(":") &&
      f.id !== "budget" &&
      f.id !== "defaultBudget" &&
      f.choices.length > 0,
  );
}
export function canSuggest(text: string) {
  return (
    text.length < 240 &&
    !/密钥|秘钥|密码|凭据|令牌|私钥|授权|连接|数据库连接|key|password|token|secret|authorization|\/|@|=|header|[a-z0-9_-]{20,}/i.test(
      text,
    )
  );
}
export function readSuggestion(raw: string, fields: Field[]): Edit[] {
  const available = publicFields(fields);
  let entries: unknown;
  try {
    entries = JSON.parse(raw.trim().replace(/^\x60{3}(?:json)?\s*|\s*\x60{3}$/gi, ""));
  } catch {
    return [];
  }
  if (!Array.isArray(entries) || entries.length > 6) return [];
  const result: Edit[] = [];
  for (const item of entries) {
    if (!Array.isArray(item) || item.length !== 2 || typeof item[0] !== "string") return [];
    const field = available.find((f) => f.id === item[0]);
    const index = item[1];
    if (
      !field ||
      result.some((e) => e.id === field.id) ||
      !(index === null || (Number.isInteger(index) && index >= 0 && index < field.choices.length))
    )
      return [];
    result.push({ id: field.id, from: field.current, next: index === null ? undefined : field.choices[index].value });
  }
  return result;
}
export async function suggestSettings(
  text: string,
  fields: Field[],
  taskId: string,
  providerId: string | null,
  model: string,
) {
  if (!canSuggest(text)) return [];
  const catalog = publicFields(fields).map((f) => [f.id, f.label, f.choices.map((c) => c.label)]);
  const request = await opsApi.aiChat(
    [
      {
        role: "system",
        content:
          "Identify preferences for the Work application only. Return JSON [[id, optionIndex], ...]. Use the exact id and zero-based option index, null for an unclear value. If the request is unrelated, negated, about remote operations, or ambiguous in scope, return []. Do not invent settings. These are [id,label,options] " +
          JSON.stringify(catalog),
      },
      { role: "user", content: text },
    ],
    taskId,
    { providerId, model },
  );
  return readSuggestion(request.content, fields);
}
