import SwiftUI

// A step is addressed by its backend index, never by the currently selected
// conversation. The final snapshot replaces all provisional output.
extension Workspace {
  func streamStep(_ event: AgentEvent, row: Int) {
    guard let n = event.stepIndex, var turn = chats[row].current, turn.active else { return }
    let index = JSON.int(Int64(n))
    if !turn.steps.contains(where: { $0["index"] == index }) {
      turn.steps.append(
        .object(["index": index, "state": "running", "tool": .string(event.tool ?? "工具执行")]))
    }
    guard let i = turn.steps.firstIndex(where: { $0["index"] == index }) else { return }
    var step = turn.steps[i].object
    if event.kind == "tool_output" || event.kind == "tool_started", step["state"] != "running" {
      return
    }
    if let child = event.childRun { step["childRun"] = child }
    if let ms = event.elapsedMs { step["elapsedMs"] = .int(Int64(ms)) }
    for (key, value) in [
      ("planStepId", event.planStepId), ("groupId", event.groupId), ("category", event.category),
      ("risk", event.risk), ("serverId", event.serverId), ("childId", event.childId),
      ("summary", event.summary), ("command", event.command), ("callId", event.callId),
      ("state", event.state), ("tool", event.tool), ("path", event.path),
    ] {
      if let value { step[key] = .string(value) }
    }
    for (key, value) in [("stdout", event.stdout), ("stderr", event.stderr)] {
      if let value {
        let prefix = event.kind == "tool_output" ? (step[key]?.text ?? "") : ""
        step[key] = .string(String((prefix + value).suffix(65536)))
      }
    }
    if let exit = event.exitCode { step["exitCode"] = .int(Int64(exit)) }
    turn.steps[i] = .object(step)
    chats[row].turns[chats[row].turns.count - 1] = turn
  }
  func reconciledSteps(_ snapshot: AgentSnapshot, previous: [JSON]) -> [JSON] {
    guard snapshot.status == "running" || snapshot.status == "waiting" else {
      return snapshot.steps
    }
    var steps = snapshot.steps
    for old in previous where old["state"] == "running" && old["index"] != .null {
      guard let i = steps.firstIndex(where: { $0["index"] == old["index"] }) else {
        steps.append(old)
        continue
      }
      guard steps[i]["state"] == "running" else { continue }
      var next = steps[i].object
      for k in ["stdout", "stderr"] where old[k].text.hasPrefix(steps[i][k].text) {
        next[k] = old[k]
      }
      steps[i] = .object(next)
    }
    return steps
  }
}

extension Workspace {
  func focusInput() {
    if let editor = messageEditor {
      editor.window?.makeFirstResponder(editor)
      editor.setSelectedRange(NSRange(location: editor.string.utf16.count, length: 0))
    }
  }
  func appendDraft(_ value: String) {
    draft += (draft.isEmpty || draft.hasSuffix("\n") ? "" : "\n") + value
    Task {
      await Task.yield()
      focusInput()
    }
  }
}
