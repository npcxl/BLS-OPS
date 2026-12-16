import { act } from "react";
import { createRoot } from "react-dom/client";
import { EditorView } from "@uiw/react-codemirror";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import { opsApi } from "@/api/ops-api";
import FileEditorModal from "../FileEditorModal";
import CodeText from "../preview/CodeText";

const path = "/opt/fe-test/nginx.conf";
const content = "# demo\nserver { listen 80; root /var/www; try_files $uri =404; }";
const version = { size: content.length, sha256: "test" };

describe("file syntax highlighting", () => {
  let holder: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;

  beforeEach(() => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    holder = document.body.appendChild(document.createElement("div"));
    root = createRoot(holder);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    holder.remove();
    vi.useRealTimers();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  function highlightedView() {
    const view = EditorView.findFromDOM(document.querySelector(".cm-content")!)!;
    expect(view.state.doc.toString()).toBe(content);
    const spans = Array.from(view.dom.querySelectorAll(".cm-line span"));
    const styles = ["listen", "80", "/var/www", "$uri"].map((text) =>
      spans.find((span) => span.textContent === text)?.className,
    );
    expect(styles.every(Boolean)).toBe(true);
    expect(new Set(styles).size).toBe(4);
    return view;
  }

  async function openEditor() {
    const onClose = vi.fn();
    const onSaved = vi.fn();
    vi.spyOn(opsApi, "sftpReadFile").mockResolvedValue({ path, content, version, size: version.size, binary: false });
    const save = vi.spyOn(opsApi, "sftpSaveEditorFile");
    await act(async () => root.render(
      <FileEditorModal sessionId="fixture" path={path} name="nginx.conf" onSaved={onSaved} onClose={onClose} />,
    ));
    const view = highlightedView();
    const append = (insert: string) => act(async () => {
      view.dispatch({ changes: { from: view.state.doc.length, insert } });
    });
    const click = (pattern: RegExp) => act(async () => {
      Array.from(document.querySelectorAll("button")).find((b) => pattern.test(b.textContent!.trim()))!.click();
    });
    const shortcut = () => act(async () => {
      view.contentDOM.dispatchEvent(new KeyboardEvent("keydown", {
        key: "s", ctrlKey: true, bubbles: true, cancelable: true,
      }));
    });
    return { view, save, append, click, shortcut, onClose, onSaved };
  }

  const nextVersion = { size: 128, sha256: "second" };
  const status = () => document.querySelector('[role="status"]')?.textContent;

  it("keeps the editor open for repeated button and shortcut saves until closed manually", async () => {
    const { view, save, append, click, shortcut, onClose, onSaved } = await openEditor();
    save.mockResolvedValue({ status: "saved", version: nextVersion });
    await append("\n# first");
    await click(/Ctrl\+S/);
    expect(onClose).not.toHaveBeenCalled();
    expect(status()).toMatch(/Saved|已保存/);
    await append("\n# second");
    expect(status()).toMatch(/Unsaved|未保存/);
    await shortcut();
    expect(save.mock.calls[1]?.slice(2, 4)).toEqual([content + "\n# first\n# second", nextVersion]);
    expect(status()).toMatch(/Saved|已保存/);
    expect(onSaved).toHaveBeenCalledTimes(2);
    expect(onClose).not.toHaveBeenCalled();
    expect(view.dom.isConnected).toBe(true);
    await click(/^(Close|关闭)$/);
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("keeps changes made during a pending save marked unsaved", async () => {
    const { save, append, click, shortcut, onClose } = await openEditor();
    let finish!: () => void;
    save.mockImplementationOnce(() => new Promise((resolve) => {
      finish = () => resolve({ status: "saved", version: nextVersion });
    }));
    await append("\n# first");
    await shortcut();
    await append("\n# still typing");
    await act(async () => finish());
    expect(status()).toMatch(/Unsaved|未保存/);
    await click(/^(Cancel|取消)$/);
    expect(onClose).not.toHaveBeenCalled();
    expect(document.body.textContent).toMatch(/Discard unsaved changes|放弃未保存/);
  });

  it("does not show success or close after a failed write", async () => {
    const { save, append, shortcut, onSaved, onClose } = await openEditor();
    save.mockRejectedValueOnce(new Error("write failed"));
    await append("\n# new");
    await shortcut();
    expect(status()).toMatch(/Unsaved|未保存/);
    expect(onSaved).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("dismisses only the conflict dialog after an explicit overwrite", async () => {
    const { save, append, click, onClose } = await openEditor();
    save.mockResolvedValueOnce({ status: "conflict", current: nextVersion })
      .mockResolvedValueOnce({ status: "saved", version: { ...nextVersion, sha256: "third" } });
    await append("\n# local");
    await click(/Ctrl\+S/);
    expect(status()).toMatch(/Unsaved|未保存/);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    await click(/Overwrite anyway|仍然覆盖/);
    // The confirmation modal stays mounted during its exit transition.
    await act(async () => { await vi.advanceTimersByTimeAsync(200); });
    expect(save.mock.calls[1]?.[3]).toEqual(nextVersion);
    expect(document.body.textContent).not.toMatch(/Overwrite anyway|仍然覆盖/);
    expect(status()).toMatch(/Saved|已保存/);
    expect(onClose).not.toHaveBeenCalled();
  });

  it("highlights the read-only preview", async () => {
    await act(async () => root.render(<CodeText text={content} path={path} />));
    expect(highlightedView().state.readOnly).toBe(true);
  });

  it("keeps unsaved text and version when switching to plain text", async () => {
    const { view, save, append, click } = await openEditor();
    save.mockResolvedValue({ status: "saved", version });
    const note = "\n# updated";
    await append(note);
    await click(/Nginx/);
    const options = Array.from(document.querySelectorAll<HTMLElement>('[role="option"]'));
    await act(async () => options.find((o) => /^(Plain text|纯文本)$/.test(o.textContent!.trim()))!.click());
    expect(view.dom.isConnected).toBe(true);
    expect(view.dom.querySelector(".cm-line span")).toBeNull();
    expect(view.state.doc.toString()).toBe(content + note);
    await click(/Ctrl\+S/);
    expect(save.mock.calls[0]?.slice(0, 4)).toEqual(["fixture", path, content + note, version]);
  });
});
