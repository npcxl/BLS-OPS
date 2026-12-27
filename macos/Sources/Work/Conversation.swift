import CryptoKit
import SwiftUI

@MainActor func copyText(_ value: String) {
  NSPasteboard.general.clearContents()
  NSPasteboard.general.setString(value, forType: .string)
}
extension Workspace {
  func inspect(_ tab: InspectorTab) {
    selectPane(InspectorInstance(tab))
  }

  func choiceFor(_ row: ExtremeWorkspace) -> ChatModel {
    if let chosen = row.modelChoice, !chosen.provider.isEmpty { return chosen }
    return ChatModel(provider: provider, model: model, effort: effort, budget: budget)
  }
  func saveChoice() {
    let choice = ChatModel(provider: provider, model: model, effort: effort, budget: budget)
    edit(selected) { $0.modelChoice = choice }
  }
  func syncProviderModels(id: String) {
    guard !id.isEmpty else { return }
    Task {
      guard
        let refreshed = try? await runtime.call("ai_provider_models", ["id": .string(id)]),
        !refreshed.list.isEmpty
      else { return }
      try? await refresh()
    }
  }
  func policyKey(_ row: ExtremeWorkspace) -> String {
    let prefs = UserDefaults.standard
    let s = servers.first { $0.id == row.serverId }
    let choice = choiceFor(row)
    let tools = row.selectedTools(mcp).map(\.identity).joined(separator: "\n")
    let fields: [String] = [
      (dbGrants[row.id] ?? []).sorted().joined(separator: ","), row.database?.id ?? "",
      row.serverId, s?.host ?? "", String(s?.port ?? 0), s?.username ?? "",
      s?.credential_id ?? "", row.database == nil ? sessions[row.serverId] ?? "" : "",
      choice.provider, providers.first(where: { $0.id == choice.provider })?.base_url ?? "",
      choice.model, effectiveMode(row), String(allowSudo),
      choice.effort, String(choice.budget ?? 0),
      tools, protectedPaths.serialized,
      (row.disabledSkills ?? []).sorted().joined(separator: ","),
      (skillChecks[sessions[row.serverId] ?? ""] ?? []).sorted().joined(separator: ","),
      row.preference ?? "自动",
      String(prefs.bool(forKey: "skipWriteBackup")), String(prefs.bool(forKey: "skipDeleteBackup")),
    ]
    return Data(SHA256.hash(data: Data(JSON.array(fields.map(JSON.string)).serialized.utf8)))
      .base64EncodedString()
  }

  func submit(resume: Bool = false, override: String? = nil, alternate: Bool = false) {
    if !resume && override == nil && dispatchDraft() { return }
    guard let row = chat, !loading.contains(row.id), !uploading.contains(row.id) else { return }
    let attachments = override == nil && !resume ? media[row.id] ?? [] : []
    let typed = (override ?? row.draft).trimmingCharacters(in: .whitespacesAndNewlines)
    let fromDraft = override == nil && !resume
    let context = row.requestContext(nil, fromDraft: fromDraft)
    let raw =
      typed.isEmpty && !attachments.isEmpty
      ? "请分析所附媒体。" : typed.isEmpty && context.hasMaterial ? "请分析所选材料。" : typed
    let input = context.text(raw)
    guard resume || !input.isEmpty else { return }
    if row.current?.active == true {
      guard !resume else { return }
      if shouldQueue(row, option: alternate, hasMedia: !attachments.isEmpty) || override != nil {
        let entry = QueuedMessage(
          text: raw, policyKey: policyKey(row), context: context, filenames: attachments.map(\.name)
        )
        if !attachments.isEmpty {
          queuedMedia[entry.id] = attachments
          media[row.id] = nil
        }
        if row.database == nil, sessions[row.serverId] == nil {
          autoQueue.remove(row.id)
        } else if row.queue.isEmpty {
          autoQueue.insert(row.id)
        }
        var tray = trayStates[row.id] ?? TraySelection()
        tray.enqueued()
        trayStates[row.id] = tray
        let choice = choiceFor(row)
        edit(row.id) {
          $0.modelChoice = choice
          $0.outbox = $0.queue + [entry]
          if fromDraft {
            $0.draft = ""
            $0.draftContext?.references = []
          }
        }
      } else {
        steer(row, input, queued: nil)
      }
      return
    }
    let continueTask = fromDraft && row.pasted != true && row.database == nil && attachments.isEmpty
      && context.references.isEmpty && row.current?.canResume == true
      && ReplyRecovery.requestsCheckpoint(typed)
    startTurn(row, input: input, resume: resume || continueTask, queued: nil, fromDraft: fromDraft)
  }

  func updateQueue(_ id: String, _ change: (inout [QueuedMessage]) -> Void) {
    edit(id) { row in
      var list = row.queue
      change(&list)
      for old in row.queue where !list.contains(where: { $0.id == old.id }) {
        queuedMedia[old.id] = nil
      }
      row.outbox = list
      if list.isEmpty {
        autoQueue.remove(id)
        trayStates[id]?.drained()
      }
      if let editor = queueEditing[id], !list.contains(where: { $0.id == editor.id }) {
        queueEditing[id] = nil
      }
    }
  }

  func accepted(_ id: String, _ queued: String?) {
    if let queued { updateQueue(id) { $0.removeAll { $0.id == queued } } }
  }
  func deliveryFailure(_ id: String, _ queued: String?, _ reason: String) {
    autoQueue.remove(id)
    if let queued {
      updateQueue(id) { items in
        if let i = items.firstIndex(where: { $0.id == queued }) { items[i].error = reason }
      }
    } else {
      error = reason
    }
  }
  func advance(_ id: String) {
    guard !loading.contains(id), !uploading.contains(id),
      let row = chats.first(where: { $0.id == id }),
      row.current?.status == "success", let entry = row.queue.first,
      queueEditing[id]?.id != entry.id, entry.error == nil
    else { return }
    guard policyKey(row) == entry.policyKey else {
      deliveryFailure(id, entry.id, "服务器、模型或权限配置已变化，请核对后重新发送。")
      return
    }
    guard autoQueue.contains(id) else { return }
    startTurn(row, input: entry.input, resume: false, queued: entry.id, fromDraft: false)
  }

  func sendQueued(_ entry: QueuedMessage) {
    guard let row = chat, !loading.contains(row.id), !pending else { return }
    guard row.queue.contains(where: { $0.id == entry.id }), queueEditing[row.id]?.id != entry.id
    else { return }
    if row.current?.active == true {
      guard
        queueConstraint(
          row, hasMedia: entry.filenames?.isEmpty == false,
          hasMaterial: entry.context?.hasMaterial == true) == nil
      else { return }
      steer(row, entry.input, queued: entry.id)
    } else {
      startTurn(row, input: entry.input, resume: false, queued: entry.id, fromDraft: false)
    }
  }

  func record(
    _ task: String, _ kind: String, _ title: String, _ detail: String, callID: String? = nil
  ) {
    guard let row = chats.first(where: { $0.turns.contains(where: { $0.id == task }) }) else {
      return
    }
    edit(row.id) { c in
      guard let index = c.turns.firstIndex(where: { $0.id == task }) else { return }
      if kind == "answer" { c.turns[index].questionDraft = nil }
      let note = TurnNote(
        kind: kind, title: title, detail: detail, position: c.turns[index].steps.count,
        callID: callID)
      c.turns[index].notes = (c.turns[index].notes ?? []) + [note]
    }
  }
  func steer(_ row: ExtremeWorkspace, _ text: String, queued: String?) {
    guard let task = row.current?.id else { return }
    loading.insert(row.id)
    perform {
      defer {
        self.loading.remove(row.id)
        self.advance(row.id)
      }
      do {
        let ok = try await self.runtime.call(
          "ai_agent_steer", ["taskId": .string(task), "text": .string(text)])
        guard ok.flag else { throw WorkError("当前步骤无法补充要求，可改为完成后发送。") }
        self.record(task, "steer", "已补充要求", text)
        if queued == nil { self.consumeDraft(row) }
        self.accepted(row.id, queued)
      } catch { self.deliveryFailure(row.id, queued, error.localizedDescription) }
    }
  }

  func decide(_ method: String, _ args: Args = [:], remember: Bool = false) {
    guard let row = chat, let task = row.current?.id, row.current?.active == true,
      !deciding.contains(task)
    else { return }
    let question = snapshot?.pendingQuestion
    let approval = snapshot?.pendingApproval
    var title = ""
    var detail = ""
    if method == "approve" {
      guard let approval, !approval.expired(at: .now), approval["callId"] == args["callId"] else {
        return
      }
      title = args["allow"]?.flag == true ? "已允许本次操作" : "已拒绝本次操作"
      detail =
        approval["summary"].text.isEmpty ? approval["command"].text : approval["summary"].text
    } else if method == "answer" {
      guard let question, !question.expired(at: .now), question["questionId"] == args["questionId"]
      else { return }
      title = question["question"].text
      let selected = args["selected"]?.list ?? []
      let labels = question["options"].list.filter { selected.contains($0["id"]) }.map {
        $0["label"].text
      }
      detail = (labels + [args["custom"]?.text ?? ""]).filter { !$0.isEmpty }.joined(separator: "、")
      guard !detail.isEmpty else { return }
    } else if method == "cancel" {
      autoQueue.remove(row.id)
    } else {
      return
    }
    let replyID = (args["callId"] ?? args["questionId"])?.text
    if let replyID, answered.contains(task + "/" + replyID) { return }
    cardFailures[task] = nil
    if row.current?.deployment == true {
      if method == "cancel" { composeRuns[task]?.cancel() }
      return
    }
    if row.database != nil {
      decideDatabase(row, task: task, method: method, args: args)
      return
    }
    deciding.insert(task)
    perform {
      defer { self.deciding.remove(task) }
      do {
        let ok = try await self.runtime.call(
          "ai_agent_" + method, args.merging(["taskId": .string(task)]) { _, new in new })
        guard ok.flag else { throw WorkError("请求已失效，请检查最新状态。") }
        if let replyID { self.answered.insert(task + "/" + replyID) }
        if method != "cancel" {
          self.record(task, method, title, detail, callID: args["callId"]?.text)
        }
        if remember && method == "answer" && !UserDefaults.standard.bool(forKey: "work.memoryOff") {
          let memory = ExtremeMemory(
            title: String(title.prefix(70)), content: title + "\n" + detail, scope: "global")
          do {
            try await self.runtime.call("extreme_memory_save", ["memory": try .encode(memory)])
          } catch { self.error = "回答已提交，保存记忆失败。" + error.localizedDescription }
        }
      } catch {
        let live = self.snapshots[task]
        if replyID == nil || live?.pendingApproval?["callId"].text == replyID
          || live?.pendingQuestion?["questionId"].text == replyID
        {
          self.cardFailures[task] = error.localizedDescription
        }
      }
      await self.sync(task)
    }
  }
}
