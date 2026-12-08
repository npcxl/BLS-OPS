import { readFileSync, writeFileSync } from "node:fs";

const [notesPath, manifestPath] = process.argv.slice(2);
if (!notesPath || !manifestPath) throw new Error("Expected release notes and updater manifest paths");
const notes = readFileSync(notesPath, "utf8").replace(/^\uFEFF/, "").trim();
if (!/^## 中文[^\S\r\n]*\r?\n[\s\S]*?\S[\s\S]*?^## English[^\S\r\n]*\r?\n[\s\S]*?\S/m.test(notes)) {
  throw new Error("Release notes must contain Chinese and English sections");
}
const manifest = JSON.parse(readFileSync(manifestPath, "utf8").replace(/^\uFEFF/, ""));
manifest.notes = notes;
writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`);
