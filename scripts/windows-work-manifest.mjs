import { readFileSync, writeFileSync, statSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';

const [step, folder, version, product = "bls-ops-windows-work"] = process.argv.slice(2);
if (!/^\d+\.\d+\.\d+$/.test(version)) throw Error("Expected a stable version");
if (!["bls-ops-windows-work", "airlock-windows"].includes(product)) throw Error("Unknown Windows product");
const payload = join(folder, "work-payload.json");
const target = join(folder, "windows-work.json");
const file = join(folder, `${product}-${version}-x86_64-setup.exe`);
const notes = "crates/app/WINDOWS_NOTES.md";
const read = path => readFileSync(path, "utf8").replace(/^\uFEFF/, "").replace(/\r\n/g, "\n").trim();
if(step === "prepare") {
  if(read(notes) !== read("RELEASE_NOTES.md")) throw Error("Native release notes differ");
  // Validate and synchronize with the same source as the release, then split by locale.
  writeFileSync(payload, "{}");
  execFileSync(process.execPath, ["scripts/sync-release-notes.mjs", notes, payload]);
  const [zh, en] = JSON.parse(read(payload)).notes.split(/^## English\s*$/m);
  const pkg = {
    product,
    version, arch: "x86_64",
    sha256: createHash("sha256").update(readFileSync(file)).digest("hex"),
    size: statSync(file).size,
    notes_zh: zh.replace(/^## 中文/, "").trim(),
    notes_en: en.trim()
  };
  if(!pkg.notes_zh.includes(version) || !pkg.notes_en.includes(version)) throw Error("Missing version in notes");
  writeFileSync(payload, JSON.stringify(pkg));
} else if(step === "seal") {
  const signature = read(payload + ".sig");
  const data = readFileSync(payload);
  const pkg = JSON.parse(data);
  if(pkg.product !== product || pkg.version !== version || !signature) throw Error("Missing update signature");
  writeFileSync(target, JSON.stringify({payload:data.toString("base64"), signature}) + "\n");
} else {
  throw Error("Expected prepare or seal");
}
