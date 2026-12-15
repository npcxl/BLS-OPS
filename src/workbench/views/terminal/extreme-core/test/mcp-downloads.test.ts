import { afterEach, expect, it } from "vitest";
import {
  beginDownload, clearDownloadHistory, removeDownload, updateDownload, useMcpDownloads,
} from "../mcp-downloads";

afterEach(() => useMcpDownloads.setState([], true));

it("keeps every active task and bounds recent results independently of search", () => {
  const active = beginDownload("one", "First", true);
  expect(beginDownload("one", "First", true)).toBeNull();
  const other = beginDownload("two", "Second", true);
  for (let i = 0; i < 12; i++) {
    const token = beginDownload("test" + i, "Third", true)!;
    updateDownload(token, { phase: "done", result: "已连接" });
  }
  expect(useMcpDownloads.getState()).toHaveLength(10);
  clearDownloadHistory();
  expect(useMcpDownloads.getState().map((item) => item.token)).toEqual([other, active]);
});

it("ignores stale results after retry and deletion", () => {
  const old = beginDownload("one", "First", true, "server")!;
  updateDownload(old, { phase: "attention", result: "连接失败" });
  const retry = beginDownload("one", "First", true, "server")!;
  updateDownload(old, { phase: "done" });
  expect(useMcpDownloads.getState()[0]).toMatchObject({ phase: "connecting", token: retry });
  removeDownload("server");
  updateDownload(retry, { phase: "done" });
  expect(useMcpDownloads.getState()).toHaveLength(0);
});
