import type { Translate } from "./agent-steps";

// 旧快照及当前协议把模型的 purpose / expect 放在 impact 中。只替换平台固定提示，
// 保留真实影响、备份失败等附加说明。返回值只用于展示，不回写事件或参与权限判断。
const genericTitle = /^(?:无法判断这条命令会做什么：|Cannot tell what this command does:)/;
const purposeLine = /(?:^| · )(?:这一步要做：|This step: )(.+?)(?=；影响无法判断：|; Impact cannot be determined:)/s;
const reviewNotice = /影响无法判断：(?:命令里有解析不了的部分，执行前请核对下面的原文|请核对原文)|Impact cannot be determined: part of the command could not be parsed; review the command below before approving/;
const duplicateNotice = /；需要二次确认：命令里有无法解析的部分，执行前请核对原文|; extra confirmation required: Part of the command could not be parsed; review it before approving/;

export function genericCommandTitle(title: string | null | undefined) {
  return genericTitle.test(title?.trim() ?? "");
}

export function commandPresentation(
  summary: string | null | undefined,
  impact: string | null | undefined,
  t: Translate,
) {
  const title = summary?.trim() ?? "";
  const detail = impact?.trim() ?? "";
  if (!genericCommandTitle(title)) return { title, detail, hasPurpose: false };

  const line = purposeLine.exec(detail);
  if (!line) return { title, detail, hasPurpose: false };
  const [purpose, expected] = line[1].split(/（预期：| \(expected: /, 2);
  if (!purpose.trim()) return { title, detail, hasPurpose: false };

  const prefix = detail.slice(0, line.index);
  const remaining = detail.slice(line.index + line[0].length)
    .replace(/^(?:；|; )/, "")
    .replace(reviewNotice, () => t("按写入操作审批，影响范围需人工核对"))
    .replace(duplicateNotice, "");
  const expectation = expected ? t("预期结果为{{result}}", { result: expected.replace(/[）)]$/, "") }) : "";
  return {
    title: purpose.trim(),
    detail: [prefix, expectation, remaining].filter(Boolean).join(" · "),
    hasPurpose: true,
  };
}
