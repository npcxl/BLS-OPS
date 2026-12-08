import { describe, expect, it } from "vitest";
import { normalizeBrowserAddress } from "../browser-address";

describe("normalizeBrowserAddress", () => {
  it.each([
    [" baidu.com ", "https://baidu.com/"],
    ["example.com/path?q=1#title", "https://example.com/path?q=1#title"],
    ["example.com:8443/path", "https://example.com:8443/path"],
    ["localhost:8443", "https://localhost:8443/"],
    ["[::1]:8443", "https://[::1]:8443/"],
    ["http://127.0.0.1:3000", "http://127.0.0.1:3000/"],
  ])("normalizes %s", (input, expected) => {
    expect(normalizeBrowserAddress(input)).toBe(expected);
  });

  it.each([
    "", "/folder/file", "not a hostname", "https://", "http:example.com",
    "javascript:alert(1)", "data:text/html,test", "file:///etc/hosts",
    "ftp://example.com", "https://user:pass@example.com", "user@example.com",
  ])("rejects %s", (input) => {
    expect(normalizeBrowserAddress(input)).toBeNull();
  });
});
