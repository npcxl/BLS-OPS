import notes from "../../../RELEASE_NOTES.md?raw";

/** The same bilingual source is published to GitHub and the updater manifest. */
export const developmentReleaseNotes = notes;

/** Older releases may contain unstructured, single-language notes. */
export function localizedReleaseNotes(value: string, language: string): string {
  const sections = /^## (中文|English)\s*$/gm;
  const matches = [...value.matchAll(sections)];
  if (!matches.length) return value.trim();
  const desired = language.toLowerCase().startsWith("zh") ? "中文" : "English";
  const index = matches.findIndex((match) => match[1] === desired);
  if (index < 0) return "";
  const start = matches[index].index! + matches[index][0].length;
  const end = matches[index + 1]?.index ?? value.length;
  return value.slice(start, end).trim();
}
