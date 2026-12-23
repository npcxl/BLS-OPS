import { act, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import "@/i18n";
import { NamePromptModal } from "@/workbench/views/remote-file/NamePromptModal";
import { AutomationTimePicker } from "@/workbench/views/terminal/extreme-core/automation/AutomationTimePicker";
import { request, nativeReady } from "./bridge";
import { iconKey, useTypeIcon } from "./type-icons";
import { useCalendarDateInput } from "./inputs";
import { transferSummary } from "./transfers";

vi.mock("./bridge", async original => ({
  ...(await original<typeof import("./bridge")>()),
  nativeReady: vi.fn(() => true),
  request: vi.fn(),
}));

let host: HTMLDivElement, root: ReturnType<typeof createRoot>;
beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  vi.mocked(nativeReady).mockReturnValue(true);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

it("groups icon requests by type without sending filenames or resolving symlinks", async () => {
  expect(iconKey("symlink", "a.txt")).toBe("");
  expect(iconKey("file", ".profile")).toBe("generic");
  expect(iconKey("directory", "private.txt")).toBe("folder");
  vi.mocked(request).mockResolvedValueOnce(JSON.stringify({ "ext:txt": "YWJj" }));
  function Row({ name }: { name: string }) {
    return <span>{useTypeIcon("file", name)}</span>;
  }
  await act(async () => root.render(<><Row name="private.TXT"/><Row name="notes.txt"/></>));
  expect(request).toHaveBeenCalledWith("typeIcons", { keys: ["ext:txt"] });
  expect(host.querySelectorAll("span")[1].textContent).toMatch(/^data:image\/png/);
  await act(async () => root.render(<Row name="again.txt"/>));
  expect(request).toHaveBeenCalledTimes(1);
});

const dialog = () => ({
  title: "New folder", initial: "test", label: "Folder name", submitLabel: "Create",
  validate: (name: string) => name.includes("/") ? "invalid name" : null,
  onConfirm: vi.fn(async () => {}),
});
it("submits a valid name once through the original handler", async () => {
  const data = dialog(), saved = vi.fn();
  vi.mocked(request).mockResolvedValueOnce("ok: 新建:文件 ");
  await act(async () => root.render(<StrictMode>
    <NamePromptModal dialog={data} onClose={vi.fn()} onSaved={saved} />
  </StrictMode>));
  expect(request).toHaveBeenCalledTimes(1);
  expect(data.onConfirm).toHaveBeenCalledWith("新建:文件");
  expect(saved).toHaveBeenCalledTimes(1);
});
it("leaves invalid names editable without invoking SFTP", async () => {
  const data = dialog();
  vi.mocked(request).mockResolvedValueOnce("ok:bad/name");
  await act(async () => root.render(<NamePromptModal dialog={data} onClose={vi.fn()} onSaved={vi.fn()} />));
  expect(data.onConfirm).not.toHaveBeenCalled();
  expect(document.querySelector<HTMLInputElement>('[role="dialog"] input')?.value).toBe("bad/name");
});
it("never opens a Mac sheet on another platform", async () => {
  vi.mocked(nativeReady).mockReturnValue(false);
  await act(async () => root.render(<NamePromptModal dialog={dialog()} onClose={vi.fn()} onSaved={vi.fn()} />));
  expect(request).not.toHaveBeenCalled();
  expect(document.querySelector('[role="dialog"]')).not.toBeNull();
});
it("distinguishes cancellation, future times and explicit clearing", async () => {
  const next = Math.ceil(Date.now()/60000)*60000 + 3600000;
  const change = vi.fn();
  await act(async () => root.render(<AutomationTimePicker value={next+60000} now={Date.now()} onChange={change}/>));
  for (const result of ["cancel", "ok:"+next, "ok:0"]) {
    vi.mocked(request).mockResolvedValueOnce(result);
    await act(async () => host.querySelector("button")!.click());
  }
  expect(change.mock.calls).toEqual([[next],[0]]);
});
it("weights transfers by bytes, ignores completed items and never fabricates unknown sizes", () => {
  const a = { state: "running" as const, size_known: true, total: 100, transferred: 50 };
  expect(transferSummary([a,{...a,total:300}]).progress).toBe(0.25);
  expect(transferSummary([{...a,state:"completed"}]).progress).toBe(-1);
  expect(transferSummary([a,{...a,size_known:false}]).unknown).toBe(true);
});
it("allows past dates and clearing in dateOnly calendar sheet while honoring min", async () => {
  const past = new Date(2024, 0, 15).getTime();
  const min = new Date(2024, 0, 10).getTime();
  const tooEarly = new Date(2024, 0, 5).getTime();
  const apply = vi.fn();
  const fallback = vi.fn();
  function Field() {
    const open = useCalendarDateInput();
    return (
      <button
        type="button"
        onClick={(e) =>
          open(e.currentTarget, { title: "Date", hint: "", locale: "zh-CN", value: past, min, confirm: "OK", cancel: "Cancel", clear: "Clear" }, apply, fallback)
        }
      />
    );
  }
  await act(async () => root.render(<Field />));
  for (const reply of ["cancel", "ok:" + tooEarly, "ok:" + past, "ok:0"]) {
    vi.mocked(request).mockResolvedValueOnce(reply);
    await act(async () => host.querySelector("button")!.click());
  }
  expect(request).toHaveBeenCalledWith("dateInput", expect.objectContaining({ dateOnly: true, shortcuts: [], min }));
  expect(fallback).toHaveBeenCalledTimes(1);
  expect(apply.mock.calls).toEqual([[past], [0]]);
});
