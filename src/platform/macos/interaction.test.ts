import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { emitTo } from "@tauri-apps/api/event";
import { parseLink, alignSplit } from "./navigation";
import { commentLines, itemCommand, terminalCommand } from "./keys";
import { macNotice, noticeAction, dismissMacNotice } from "./notices";
import { previewAttachment } from "./files";
import { rangePaths } from "./selection";
import { accentText } from "./appearance";
import { permissionMenu } from "./controls";
import { menuEvent } from "./bridge";
import type { RemoteFileEntry } from "@/api/ops-api";

vi.mock("@tauri-apps/api/core", async original => ({
  ...(await original<typeof import("@tauri-apps/api/core")>()), isTauri: () => true,
  invoke: vi.fn(async () => true),
}));
vi.mock("@tauri-apps/api/event", async original => ({
  ...(await original<typeof import("@tauri-apps/api/event")>()), emitTo: vi.fn(async () => {}),
}));

beforeEach(() => {
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Macintosh");
  document.documentElement.dataset.opsMac = "ready";
});
afterEach(() => {
  dismissMacNotice();
  delete document.documentElement.dataset.opsMac;
  vi.restoreAllMocks();
  vi.clearAllMocks();
});
function payload() {
  return (vi.mocked(invoke).mock.calls.slice(-1)[0][1] as {
    payload: { token: string; rows: { id: string; subtitle: string; checked: boolean }[] }
  }).payload;
}
describe("macOS actions", () => {
  it("only accepts a saved target name and decodes it once", () => {
    expect(parseLink("blsops://db/%E6%95%B0%E6%8D%AE%20A")).toEqual({kind:"db",name:"数据 A"});
    expect(parseLink("blsops://server/a")).toEqual({kind:"server",name:"a"});
    for (const value of ["server/x?run=y","server/%2Fetc","user@server/a","db/..","db/name#x","db/%00","db/%","db/a/b"])
      expect(parseLink("blsops://" + value)).toBeUndefined();
  });
  it("does not implicitly confirm or replay a withdrawn approval", () => {
    const notice = { id:"extreme-approval-a", title:"Approval", buttons:[{key:"allow",label:"Allow"},{key:"deny",label:"Deny"}] };
    const fallback = vi.fn();
    macNotice(notice, fallback);
    const first = payload().token;
    macNotice(notice, fallback);
    const second = payload().token;
    noticeAction("allow", first);
    expect(emitTo).not.toHaveBeenCalled();
    noticeAction("deny", second);
    noticeAction("allow", second);
    expect(emitTo).toHaveBeenCalledTimes(1);
    expect(emitTo).toHaveBeenCalledWith("main","desktop-notification:decide",{id:notice.id,key:"deny"});
    expect(fallback).not.toHaveBeenCalled();
  });
  it("uses the desktop fallback once when native delivery is unavailable", async () => {
    vi.mocked(invoke).mockResolvedValueOnce(false);
    const fallback = vi.fn();
    macNotice({ id:"extreme-t",title:"Done" },fallback);
    await vi.waitFor(() => expect(fallback).toHaveBeenCalledOnce());
    noticeAction("fallback",payload().token);
    expect(fallback).toHaveBeenCalledOnce();
  });
  it("keeps the selected permission and its explanation", () => {
    const button = document.createElement("button");
    document.body.append(button);
    const choose = vi.fn();
    permissionMenu(button,[{value:"ask",label:"Ask",description:"Confirm each write"}],"ask",choose,vi.fn());
    const row = payload().rows[0];
    expect(row.checked).toBe(true);
    expect(row.subtitle).toBe("Confirm each write");
    menuEvent("context:" + row.id);
    expect(choose).toHaveBeenCalledWith(0);
    button.remove();
  });
  it("only previews existing, non-sensitive attachment data", async () => {
    expect(await previewAttachment("secret.txt",null,"data:text/plain;base64,QQ==")).toBe(false);
    expect(await previewAttachment("file.txt",null,"https://example.com")).toBe(false);
    expect(invoke).not.toHaveBeenCalled();
    expect(await previewAttachment("file.txt",null,"data:text/plain;base64,QQ==")).toBe(true);
  });
  it("ranges follow displayed order in both directions", () => {
    const entries = ["a","d","b","c"].map(path => ({path} as RemoteFileEntry));
    expect([...rangePaths(entries,"c","d")]).toEqual(["d","b","c"]);
    expect([...rangePaths(entries,"a","b")]).toEqual(["a","d","b"]);
  });
  it("honors composition and key repeat when renaming or removing", () => {
    const rename = vi.fn(), remove = vi.fn();
    const run = (key:string, metaKey=false, repeat=false, isComposing=false) => itemCommand({
      key, metaKey, repeat, nativeEvent:{isComposing}, preventDefault:vi.fn(),stopPropagation:vi.fn(),
    } as unknown as React.KeyboardEvent, rename, remove);
    run("Enter",false,false,true);
    run("Enter");
    run("Backspace",true);
    run("Backspace",true,true);
    expect(rename).toHaveBeenCalledOnce();
    expect(remove).toHaveBeenCalledOnce();
  });
  it("round trips SQL comments without swallowing the next line", () => {
    const sql = "  a\nb\nc";
    const first = commentLines(sql,0,6);
    expect(first).toEqual({ from:0,to:5,text:"  -- a\n-- b" });
    expect(commentLines(first.text,0,first.text.length).text).toEqual("  a\nb");
  });
  it("zooms xterm and leaves command K to the palette", () => {
    const term = {options:{fontSize:13}};
    const fit = {fit:vi.fn()};
    const key = (key:string) => terminalCommand(new KeyboardEvent("keydown",{key,metaKey:true}),
      term as Parameters<typeof terminalCommand>[1], fit);
    expect(key("+")).toBe(true);
    expect(term.options.fontSize).toBe(14);
    key("0");
    expect(term.options.fontSize).toBe(13);
    expect(key("k")).toBe(false);
    expect(fit.fit).toHaveBeenCalledTimes(2);
  });
  it("snaps only docked macOS panels", () => {
    const pane = document.createElement("aside");
    pane.dataset.paneView = "split";
    expect(alignSplit(358,pane)).toBe(360);
    pane.dataset.paneOverlay = "true";
    expect(alignSplit(358,pane)).toBe(358);
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Windows NT");
    delete pane.dataset.paneOverlay;
    expect(alignSplit(358,pane)).toBe(358);
  });
  it("uses contrasting text for light and dark accents", () => {
    expect(accentText("255 205 0")).toBe("#111");
    expect(accentText("20 31 75")).toBe("#fff");
  });
});
