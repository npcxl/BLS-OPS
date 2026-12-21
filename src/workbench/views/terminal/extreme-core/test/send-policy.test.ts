import { describe, expect, it } from "vitest";
import type { ExtremeMessage } from "@/stores/extreme-store";
import type { TaskCardModel } from "../task-view";
import { needsDecision, runningSendMode } from "../composer/send-policy";
import { turnInProgress } from "../view/turn-state";

describe("Work send policy", () => {
  const task = { id: "current", status: "running" } as TaskCardModel;
  const messages: ExtremeMessage[] = [{
    id: "answer", taskId: task.id, role: "assistant", text: "", parts: [{
      kind: "question", id: "question", taskId: task.id, status: "pending",
      draftSelected: [], draftCustom: "", draftCustomActive: false,
      question: { questionId: "q1", taskId: task.id, question: "Which site?", kind: "single",
        options: [], allowCustom: true, deadline: 0 },
    }],
  }];

  it("pending questions block steering for their own task only", () => {
    expect(needsDecision(task, messages, false)).toBe(true);
    expect(needsDecision({ ...task, id: "other" }, messages, false)).toBe(false);
    for (const status of ["waiting", "confirming", "inspecting", "running", "verifying"] as const) {
      expect(turnInProgress({ ...task, status })).toBe(true);
    }
    for (const status of ["done", "failed", "interrupted", "cancelled"] as const) {
      expect(turnInProgress({ ...task, status })).toBe(false);
    }
    expect(runningSendMode("steer", needsDecision(task, messages, false), false, true)).toBe("queue");
  });

  it("Alt or Option requests a steer and never reverses it or bypasses an approval", () => {
    expect(runningSendMode("queue", false, false)).toBe("queue");
    expect(runningSendMode("queue", false, false, true)).toBe("steer");
    expect(runningSendMode("steer", false, false, true)).toBe("steer");
    expect(runningSendMode("steer", true, false, true)).toBe("queue");
    expect(runningSendMode("steer", false, true, true)).toBe("queue");
  });
});
