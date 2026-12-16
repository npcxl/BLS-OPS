import { classHighlighter, highlightTree } from "@lezer/highlight";
import { EditorState } from "@uiw/react-codemirror";
import { describe, expect, it } from "vitest";
import { detectFileLanguage, fileLanguages } from "../cm-language";

describe("editor language detection", () => {
  it.each([
    ["nginx.conf", "", "Nginx"],
    ["C:\\nginx\\conf.d\\site.conf.disabled-123", "", "Nginx"],
    ["/etc/nginx/sites-enabled/example.com", "", "Nginx"],
    ["/etc/nginx/conf.d/data.json", "{}", "JSON"],
    ["frontend.conf", "# demo\nserver {\n  listen 80;\n}", "Nginx"],
    ["app.conf", "[section]\nname=value", "Properties files"],
    ["Dockerfile.staging", "", "Dockerfile"],
    [".env.prod", "", "Shell"],
    ["job", "#!/usr/bin/env python3\n", "Python"],
    ["script", "#!/bin/bash\n", "Shell"],
    ["main.rs", "", "Rust"],
    ["test.TS", "", "TypeScript"],
    ["compose.yml", "", "YAML"],
    ["unknown", "plain text", undefined],
  ])("%s", (path, text, expected) => {
    expect(detectFileLanguage(path, text)?.name).toBe(expected);
  });

  it("prefers the file extension over a broader preview hint", () => {
    expect(detectFileLanguage("App.tsx", "", "typescript")?.name).toBe("TSX");
  });

  it("distinguishes nginx directives, comments, ports, paths and variables", () => {
    const doc = "# demo\nserver { listen 80; root /var/www; try_files $uri =404; }";
    const tree = detectFileLanguage("nginx.conf", doc)!.support!.language.parser.parse(doc);
    const tokens = new Map<string, string>();
    highlightTree(tree, classHighlighter, (from, to, cls) => tokens.set(doc.slice(from, to), cls));
    expect(tokens.get("# demo")).toContain("comment");
    expect(tokens.get("listen")).toContain("keyword");
    expect(tokens.get("80")).toContain("number");
    expect(tokens.get("/var/www")).toContain("string");
    expect(tokens.get("$uri")).toContain("variableName");
  });

  it("can load each offered parser as a CodeMirror extension", async () => {
    await Promise.all(fileLanguages.map(async (entry) => {
      const support = await entry.load();
      const state = EditorState.create({ doc: "hello", extensions: [support] });
      expect(support.language.isActiveAt(state, 0), entry.name).toBe(true);
    }));
  }, 15000);
});
