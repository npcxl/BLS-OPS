import "@/i18n";
import { beforeEach, afterEach, describe, expect, it, vi } from "vitest";
import { databaseApi } from "@/api/ops-api";
import type { DatabaseProfile, DbSessionInfo, DbTable, ProfileRuntimeStatus } from "@/api/types/database";
import { tablesKey, useDatabaseStore as assets } from "../database-store";
import { useDatabaseWorkbenchStore as queries } from "../database-workbench-store";

const start = {
  query_id: "q", generation: 1, state: "running" as const, connection: { label: "test", numeric: 1 },
};
const batch = { query_id: "q", generation: 1, in_flight: 0, in_flight_bytes: 0 };
const run = () => queries.getState().runStatements({
  sessionId: "s", tabId: "t", profileId: "p", statements: ["SELECT 1", "SELECT 2"],
});
const tab = () => queries.getState().tabs.t;

afterEach(() => vi.restoreAllMocks());

describe("SQL script lifecycle", () => {
  beforeEach(() => {
    queries.setState({ tabs: {}, historyEnabled: false });
    queries.getState().ensureTab("t", "p");
    vi.spyOn(databaseApi, "queryStart").mockResolvedValue(start);
    vi.spyOn(databaseApi, "queryRelease").mockResolvedValue();
  });

  it("stops on an interrupted read and releases the query", async () => {
    vi.spyOn(databaseApi, "queryNext").mockRejectedValue(new Error("disconnected"));
    await run();
    expect(databaseApi.queryStart).toHaveBeenCalledTimes(1);
    expect(databaseApi.queryRelease).toHaveBeenCalledWith("q");
    expect(tab().runState).toBe("outcome_unknown");
    expect(tab().error?.message).toContain("disconnected");
  });

  it.each(["outcome_unknown", "failed", "cancelled"] as const)("preserves %s even without an error payload", async state => {
    vi.spyOn(databaseApi, "queryNext").mockResolvedValue({
      ...batch, state: "completed",
      batch: { kind: "finished", state, elapsed_ms: 1, bytes: 0, rows: 0, truncated: false, truncation_reason: null },
    });
    await run();
    expect(tab().runState).toBe(state);
    expect(databaseApi.queryStart).toHaveBeenCalledTimes(1);
  });

  it("cancels a starting query and ignores a duplicate run", async () => {
    vi.spyOn(databaseApi, "queryCancel").mockResolvedValue("cancelling");
    vi.spyOn(databaseApi, "queryNext").mockResolvedValue({ ...batch, state: "cancelled", batch: null });
    const work = run();
    const cancel = queries.getState().cancel("t");
    expect(tab().runState).toBe("cancelling");
    await Promise.all([work, cancel, run()]);
    expect(databaseApi.queryCancel).toHaveBeenCalledWith("q");
    expect(databaseApi.queryStart).toHaveBeenCalledTimes(1);
    expect(tab().runState).toBe("cancelled");
  });

  it("does not submit another statement or update a reopened tab", async () => {
    const work = run();
    queries.getState().dispose("t");
    queries.getState().ensureTab("t", "p");
    await work;
    expect(databaseApi.queryRelease).toHaveBeenCalledWith("q");
    expect(databaseApi.queryStart).toHaveBeenCalledTimes(1);
    expect(tab().runState).toBe("idle");
  });

  it("remains busy until all statements finish", async () => {
    vi.spyOn(databaseApi, "queryNext").mockResolvedValue({
      ...batch, state: "completed",
      batch: { kind: "finished", state: "completed", elapsed_ms: 1, bytes: 0, rows: 1, truncated: false, truncation_reason: null },
    });
    const states: string[] = [];
    vi.mocked(databaseApi.queryRelease).mockImplementation(async () => {
      states.push(tab().runState);
    });
    await run();
    expect(states).toEqual(["running", "running"]);
    expect(databaseApi.queryStart).toHaveBeenCalledTimes(2);
    expect(tab().runState).toBe("completed");
    expect(tab().receivedRows).toBe(2);
  });
});

describe("connection isolation", () => {
  const profile = { id: "p", name: "local", engine: "mysql", host: "old" } as DatabaseProfile;
  const key = tablesKey("p", "db");
  beforeEach(() => {
    assets.setState({
      profiles: [profile], databases: { p: [] }, tables: { [key]: [] }, statuses: {},
      sessions: { p: { session_id: "s" } as DbSessionInfo }, sessionErrors: {}, loading: {},
    });
    vi.spyOn(databaseApi, "saveProfile").mockImplementation(async request => request.profile);
  });

  it("retains sessions on rename and invalidates them on password change", async () => {
    const renamed = { ...profile, name: "renamed" };
    await assets.getState().saveProfile(renamed, null);
    expect(assets.getState().sessions.p.session_id).toBe("s");
    await assets.getState().saveProfile(renamed, "");
    expect(assets.getState().sessions.p).toBeUndefined();
    expect(assets.getState().tables[key]).toBeUndefined();
  });

  it("ignores old table lists after editing the connection", async () => {
    let finish!: (tables: DbTable[]) => void;
    vi.spyOn(databaseApi, "tables").mockReturnValue(new Promise(resolve => { finish = resolve; }));
    const pending = assets.getState().refreshTables("p", "db");
    await assets.getState().saveProfile({ ...profile, host: "new" }, null);
    finish([{ name: "old" } as DbTable]);
    await pending;
    expect(assets.getState().tables[key]).toBeUndefined();
    expect(assets.getState().loading[key]).toBeFalsy();
  });

  it("ignores a Redis connect response after disconnect", async () => {
    assets.setState({ sessions: {} });
    vi.spyOn(databaseApi, "redisConnect").mockResolvedValue({ connected: true } as ProfileRuntimeStatus);
    const pending = assets.getState().redisConnect("p");
    await assets.getState().closeSession("p");
    await pending;
    expect(assets.getState().statuses.p).toBeUndefined();
    expect(assets.getState().redisConnecting.p).toBe(false);
  });
});
