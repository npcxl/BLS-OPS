import { LanguageDescription, LanguageSupport, StreamLanguage } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import type { EditorLanguage } from "./file-kind";

// The legacy Nginx mode classifies $uri as a number and drops ports and paths.
// Track directive boundaries instead of relying on a fixed list of known modules.
const nginx = LanguageDescription.of({
  name: "Nginx",
  filename: /^nginx.*\.conf$/i,
  extensions: ["nginx"],
  support: new LanguageSupport(StreamLanguage.define({
    name: "nginx",
    startState: () => ({ directive: true, depth: 0, quote: "", pattern: false }),
    token(stream, state) {
      if (!state.quote) {
        if (stream.eatSpace()) return null;
        if (stream.eat("#")) {
          stream.skipToEnd();
          return "comment";
        }
        if (stream.eat(/[{};]/)) {
          const mark = stream.current();
          state.directive = true;
          state.pattern = false;
          state.depth = Math.max(0, state.depth + (mark === "{" ? 1 : mark === "}" ? -1 : 0));
          return mark === ";" ? "separator" : "brace";
        }
        if (state.directive) {
          state.directive = false;
          if (stream.match(/^[\w-]+/)) return "keyword";
        }
        if (stream.match(/^~\*?|^\^~|^!~\*?/)) {
          state.pattern = stream.current() !== "^~";
          return "operator";
        }
        if (stream.match(/^\$(?:\{\w+\}|\w+)/)) return "variableName.standard";
        if (stream.match(/^(?:on|off|true|false)\b/)) return "bool";
        if (stream.match(/^\d+(?:\.\d+)*(?:ms|[kKmMgGdhsyw])?(?=[\s;}:]|$)/)) return "number";
        if (stream.eat(/[=:()]/)) return "operator";
        state.quote = stream.eat(/['"]/) || "";
      }
      if (state.quote) {
        while (!stream.eol()) {
          const c = stream.next();
          if (c === "\\") stream.next();
          else if (c === state.quote) {
            state.quote = "";
            state.pattern = false;
            break;
          }
        }
        return "string";
      }
      if (state.pattern) {
        stream.eatWhile(/[^\s;]/);
        state.pattern = false;
        return "regexp";
      }
      stream.next();
      stream.eatWhile(/[^\s;{}#$'"]/);
      return "string";
    },
    indent: (state, after, ctx) => Math.max(0, state.depth - Number(after.startsWith("}"))) * ctx.unit,
    languageData: { commentTokens: { line: "#" }, indentOnInput: /^\s*\}$/ },
  })),
});

export const fileLanguages = languages.map((lang) => lang.name === "Nginx" ? nginx : lang);
const byName = (name: string) => LanguageDescription.matchLanguageName(fileLanguages, name, false);

/** Resolve from the file first. Only inspect a short prefix for ambiguous config and extensionless scripts. */
export function detectFileLanguage(path: string, text: string, hint?: EditorLanguage) {
  const normalized = path.replace(/\\/g, "/");
  const filename = normalized.slice(normalized.lastIndexOf("/") + 1)
    .replace(/\.(?:bak|orig|sample|example|disabled(?:-\d+)?)$/i, "");
  const lower = filename.toLowerCase();
  if (/^(?:dockerfile|containerfile)(?:\.|$)/i.test(filename)) return byName("Dockerfile");
  if (/^\.env(?:\.|$)|^\.(?:bashrc|zshrc|profile|bash_profile)$|\.zsh$/i.test(filename)) return byName("Shell");
  if (/\.(?:service|timer|socket|mount|target|path|desktop|cfg)$/i.test(filename)) return byName("ini");
  if (/\.(?:jsonc|jsonl|ndjson)$/.test(lower)) return byName("JSON");
  if (/\.(?:cts|mts)$/.test(lower)) return byName("TypeScript");
  const match = LanguageDescription.matchFilename(fileLanguages, filename)
    ?? LanguageDescription.matchFilename(fileLanguages, lower);
  if (match) return match;
  if (/(?:^|\/)nginx\/(?:sites-enabled|sites-available|conf\.d|snippets)\//i.test(normalized) &&
      !/\.(?:lua|js|log|pem|crt|key)$/i.test(filename)) return nginx;
  if (hint) return byName(hint);

  const sample = text.slice(0, 4096).trimStart();
  const interpreter = /^#![^\r\n]*?\b(bash|sh|dash|zsh|ksh|python|node|perl|ruby|php|pwsh)(?:\d[\d.]*)?\b/i.exec(sample)?.[1]?.toLowerCase();
  if (interpreter) {
    if (/^(?:bash|sh|dash|zsh|ksh)$/.test(interpreter)) return byName("Shell");
    return byName(interpreter === "node" ? "JavaScript" : interpreter === "pwsh" ? "PowerShell" : interpreter);
  }
  if (/^(?:[ \t]*)(?:(?:server|http|events|stream)\s*\{|(?:upstream|location)\s+[^{}\n]*\{|(?:server_name|proxy_pass|worker_processes|fastcgi_pass)\s+\S+[^;\n]*;)/m.test(sample)) return nginx;
  if (lower.endsWith(".conf") || /^(?:\.gitconfig|\.npmrc|\.editorconfig)$/.test(lower)) return byName("ini");
  return null;
}
