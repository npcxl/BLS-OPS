import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RemoteFileEntry, TransferTask } from "@/api/ops-api";
import { filterAndSortEntries } from "../file-list-filter";
import { RemoteFileList, VIRTUALIZE_THRESHOLD } from "../RemoteFileList";
import { TransferBatchRow, TransferTaskRow } from "../TransferTaskRow";

(globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function makeEntry(overrides: Partial<RemoteFileEntry> & { name: string }): RemoteFileEntry {
  return {
    path: `/srv/${overrides.name}`,
    kind: "file",
    size: 100,
    modified_at: 1000,
    hidden: overrides.name.startsWith("."),
    ...overrides,
  };
}

describe("filterAndSortEntries", () => {
  const sample: RemoteFileEntry[] = [
    makeEntry({ name: ".env", kind: "file", size: 50, modified_at: 300 }),
    makeEntry({ name: "b.log", kind: "file", size: 2048, modified_at: 100 }),
    makeEntry({ name: "a.log", kind: "file", size: 512, modified_at: 500 }),
    makeEntry({ name: "z-dir", kind: "directory", size: 4096, modified_at: 200 }),
    makeEntry({ name: "a-dir", kind: "directory", size: 4096, modified_at: 400 }),
  ];

  it("keeps directories grouped before files and filters hidden entries when showHidden is false", () => {
    const result = filterAndSortEntries(sample, {
      query: "",
      showHidden: false,
      sortKey: "name",
      sortDir: "asc",
    });
    expect(result.map((e) => e.name)).toEqual(["a-dir", "z-dir", "a.log", "b.log"]);
  });

  it("filters by case-insensitive substring and sorts files by size desc while keeping folders first", () => {
    const result = filterAndSortEntries(sample, {
      query: "LOG",
      showHidden: true,
      sortKey: "size",
      sortDir: "desc",
    });
    expect(result.map((e) => e.name)).toEqual(["b.log", "a.log"]);
  });
});

describe("RemoteFileList virtualization and keyboard navigation", () => {
  let holder: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    holder = document.createElement("div");
    document.body.appendChild(holder);
    root = createRoot(holder);
  });

  afterEach(() => {
    act(() => root.unmount());
    holder.remove();
  });

  it("mounts only a windowed slice when directory exceeds virtualization threshold", () => {
    const total = VIRTUALIZE_THRESHOLD + 500;
    const entries = Array.from({ length: total }, (_, index) =>
      makeEntry({ name: `file-${index}.txt` }),
    );
    act(() => {
      root.render(
        <RemoteFileList
          sessionId="s1"
          cwd="/srv"
          entries={entries}
          selected={null}
          renaming={null}
          onSelect={() => undefined}
          onClearSelection={() => undefined}
          onOpen={() => undefined}
          onContextMenu={() => undefined}
          onBackgroundContextMenu={() => undefined}
          onRenameSubmit={() => true}
          onRenameCancel={() => undefined}
          onKeyDown={() => undefined}
          showList
        />,
      );
    });
    const renderedRows = holder.querySelectorAll('[role="option"]');
    expect(renderedRows.length).toBeGreaterThan(0);
    expect(renderedRows.length).toBeLessThan(80);
  });

  it("moves selection with ArrowDown / ArrowUp / End / Home and restores list focus on click", () => {
    const entries = [
      makeEntry({ name: "one.txt" }),
      makeEntry({ name: "two.txt" }),
      makeEntry({ name: "three.txt" }),
    ];
    let selected: string | null = null;
    const onSelect = vi.fn((entry: RemoteFileEntry) => {
      selected = entry.path;
    });

    const renderList = () =>
      act(() => {
        root.render(
          <RemoteFileList
            sessionId="s1"
            cwd="/srv"
            entries={entries}
            selected={selected}
            renaming={null}
            onSelect={onSelect}
            onClearSelection={() => undefined}
            onOpen={() => undefined}
            onContextMenu={() => undefined}
            onBackgroundContextMenu={() => undefined}
            onRenameSubmit={() => true}
            onRenameCancel={() => undefined}
            onKeyDown={() => undefined}
            showList
          />,
        );
      });

    renderList();
    const listbox = holder.querySelector<HTMLDivElement>('[role="listbox"]')!;
    const firstRow = holder.querySelector<HTMLButtonElement>('[role="option"]')!;

    act(() => {
      firstRow.click();
    });
    expect(selected).toBe("/srv/one.txt");
    expect(document.activeElement).toBe(listbox);

    renderList();
    act(() => {
      listbox.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    });
    expect(selected).toBe("/srv/two.txt");

    renderList();
    act(() => {
      listbox.dispatchEvent(new KeyboardEvent("keydown", { key: "End", bubbles: true }));
    });
    expect(selected).toBe("/srv/three.txt");

    renderList();
    act(() => {
      listbox.dispatchEvent(new KeyboardEvent("keydown", { key: "Home", bubbles: true }));
    });
    expect(selected).toBe("/srv/one.txt");
  });
});

describe("TransferBatchRow expansion", () => {
  it("renders child task rows when expanded", () => {
    const holder = document.createElement("div");
    document.body.appendChild(holder);
    const root = createRoot(holder);
    const tasks: TransferTask[] = Array.from({ length: 4 }, (_, index) => ({
      id: `t-${index}`,
      session_id: "s1",
      kind: "upload",
      name: `bundle-${index}.js`,
      source: `/tmp/bundle-${index}.js`,
      target: `/var/www/bundle-${index}.js`,
      total: 1024,
      transferred: 1024,
      size_known: true,
      state: index === 3 ? "failed" : "completed",
      error: index === 3 ? "permission denied" : undefined,
      batch_id: "b1",
      attempt: 1,
      revision: 1,
      created_at: index,
      updated_at: index,
    }));

    try {
      act(() => {
        root.render(
          <TransferBatchRow tasks={tasks} samples={{}} expanded onToggle={() => undefined}>
            {tasks.map((task) => (
              <TransferTaskRow
                key={task.id}
                task={task}
                busy={false}
                cancelRequested={false}
                expanded={false}
                onToggle={() => undefined}
                onCancel={() => undefined}
                onRetry={() => undefined}
              />
            ))}
          </TransferBatchRow>,
        );
      });
      expect(holder.textContent).toContain("bundle-0.js");
      expect(holder.textContent).toContain("bundle-3.js");
      expect(holder.textContent).toContain("Upload again");
    } finally {
      act(() => root.unmount());
      holder.remove();
    }
  });
});
