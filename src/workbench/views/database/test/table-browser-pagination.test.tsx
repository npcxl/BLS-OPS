import "@/i18n";
import "./zh-setup";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it, vi } from "vitest";
import { databaseApi } from "@/api/ops-api";
import type { BrowseResult, DatabaseProfile, DbSessionInfo } from "@/api/types/database";
import { TableBrowser } from "../TableBrowser";

vi.mock("../db-engines", async load => ({
  ...await load<typeof import("../db-engines")>(),
  capabilityAllows: () => true,
}));
vi.mock("../VirtualDataGrid", () => ({
  VirtualDataGrid: ({ rowOffset }: { rowOffset: number }) => <span data-offset={rowOffset} />,
}));

const session = { session_id: "s", profile_id: "p" } as DbSessionInfo;
const profile = { id: "p", engine: "mysql", read_only: true } as DatabaseProfile;
const first: BrowseResult = {
  columns: [], rows: [[]], page_size: 200, offset: 1, pagination: "offset",
  key_columns: [], next_cursor: null, has_more: true, estimated_rows: null,
  exact_rows: 201, has_reliable_key: false, truncated: false, warning: null, elapsed_ms: 1,
};

describe("table pagination", () => {
  it.each(["offset", "keyset"] as const)("clears stale rows and recovers after a failed %s page", async pagination => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    vi.spyOn(databaseApi, "tableDetail").mockRejectedValue(new Error("metadata unavailable"));
    const page = { ...first, pagination, next_cursor: pagination === "keyset" ? ["200"] : null };
    const browse = vi.spyOn(databaseApi, "browse")
      .mockResolvedValueOnce(page)
      .mockRejectedValueOnce(new Error("fetch interrupted"))
      .mockResolvedValueOnce(page);
    const host = document.createElement("div");
    document.body.appendChild(host);
    const root = createRoot(host);
    try {
      await act(async () => root.render(
        <TableBrowser tabId="t" profile={profile} session={session} database="db" table="items" onClose={() => {}} />,
      ));
      expect(host.querySelector("[data-offset]")).not.toBeNull();
      if (pagination === "offset") expect(host.textContent).toContain("第 1–1 行");
      await act(async () => host.querySelector<HTMLButtonElement>('[aria-label="下一页"]')!.click());
      expect(host.querySelector("[data-offset]")).toBeNull();
      expect(host.textContent).toContain("fetch interrupted");
      expect(browse.mock.calls[1][0].after).toEqual(page.next_cursor);
      if (pagination === "keyset") {
        await act(async () => host.querySelector<HTMLButtonElement>('[aria-label="上一页"]')!.click());
        expect(browse.mock.calls[2][0].after).toBeNull();
        expect(browse.mock.calls[2][0].offset).toBe(0);
      } else {
        await act(async () => host.querySelector<HTMLButtonElement>('[role="alert"] button')!.click());
        expect(browse.mock.calls[2][0].offset).toBe(200);
        expect(host.textContent).toContain("第 201–201 行");
      }
      expect(host.querySelector("[data-offset]")).not.toBeNull();
      expect(host.textContent).not.toContain("fetch interrupted");
    } finally {
      await act(async () => root.unmount());
      host.remove();
      vi.restoreAllMocks();
    }
  });
});
