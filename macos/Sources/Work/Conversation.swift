import CryptoKit
import SwiftUI

@MainActor func copyText(_ value: String) {
  NSPasteboard.general.clearContents()
  NSPasteboard.general.setString(value, forType: .string)
}
extension Workspace {
  func inspect(_ tab: InspectorTab) {
    lastTab[selected] = tab
    var tabs = inspectorTabs[selected] ?? []
    if !tabs.contains(tab) { tabs.append(tab) }
    inspectorTabs[selected] = tabs
    selectedTab = tab
    inspector = true
    page = .chat
  }

  func choiceFor(_ row: ExtremeWorkspace) -> ChatModel {
    if let chosen = row.modelChoice, !chosen.provider.isEmpty { return chosen }
    return ChatModel(provider: provider, model: model, effort: effort, budget: budget)
  }
  func saveChoice() {
    let choice = ChatModel(provider: provider, model: model, effort: effort, budget: budget)
    edit(selected) { $0.modelChoice = choice }
  }
  func policyKey(_ row: ExtremeWorkspace) -> String {
    if row.isDemo { return "demo" }
    let prefs = UserDefaults.standard
    let s = servers.first { $0.id == row.serverId }
    let choice = choiceFor(row)
    let fields = [
      (dbGrants[row.id] ?? []).sorted().joined(separator: ","), row.database?.id ?? "",
      row.serverId, s?.host ?? "", String(s?.port ?? 0), s?.username ?? "",
      s?.credential_id ?? "",
      choice.provider, providers.first(where: { $0.id == choice.provider })?.base_url ?? "",
      choice.model, permission,
      choice.effort, String(choice.budget ?? 0),
      enabledTools.sorted().joined(separator: "\n"), protectedPaths.serialized,
      row.preference ?? "自动",
      String(prefs.bool(forKey: "skipWriteBackup")), String(prefs.bool(forKey: "skipDeleteBackup")),
    ]
    return Data(SHA256.hash(data: Data(JSON.array(fields.map(JSON.string)).serialized.utf8)))
      .base64EncodedString()
  }

  func submit(resume: Bool = false, override: String? = nil, alternate: Bool = false) {
    guard let row = chat, !loading.contains(row.id), !uploading.contains(row.id) else { return }
    let attachments = override == nil && !resume ? media[row.id] ?? [] : []
    let typed = (override ?? row.draft).trimmingCharacters(in: .whitespacesAndNewlines)
    let input = typed.isEmpty && !attachments.isEmpty ? "请分析所附媒体。" : typed
    let fromDraft = override == nil && !resume
    guard resume || !input.isEmpty else { return }
    if row.current?.active == true {
      guard !resume else { return }
      if shouldQueue(row, option: alternate, hasMedia: !attachments.isEmpty) || override != nil {
        let entry = QueuedMessage(
          text: input, policyKey: policyKey(row), filenames: attachments.map(\.name))
        if !attachments.isEmpty {
          queuedMedia[entry.id] = attachments
          media[row.id] = nil
        }
        if row.queue.isEmpty { autoQueue.insert(row.id) }
        let choice = choiceFor(row)
        edit(row.id) {
          if !$0.isDemo { $0.modelChoice = choice }
          $0.outbox = $0.queue + [entry]
          if fromDraft { $0.draft = "" }
        }
      } else {
        steer(row, input, queued: nil)
      }
      return
    }
    startTurn(row, input: input, resume: resume, queued: nil, fromDraft: fromDraft)
  }

  func updateQueue(_ id: String, _ change: (inout [QueuedMessage]) -> Void) {
    edit(id) { row in
      var list = row.queue
      change(&list)
      for old in row.queue where !list.contains(where: { $0.id == old.id }) {
        queuedMedia[old.id] = nil
      }
      row.outbox = list
      if list.isEmpty { autoQueue.remove(id) }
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
    guard autoQueue.contains(id), !loading.contains(id), !uploading.contains(id),
      let row = chats.first(where: { $0.id == id }),
      row.current?.status == "success", let entry = row.queue.first
    else { return }
    guard policyKey(row) == entry.policyKey else {
      deliveryFailure(id, entry.id, "服务器、模型或权限配置已变化，请核对后重新发送。")
      return
    }
    startTurn(row, input: entry.text, resume: false, queued: entry.id, fromDraft: false)
  }

  func sendQueued(_ entry: QueuedMessage) {
    guard let row = chat, !loading.contains(row.id), !pending else { return }
    if row.current?.active == true {
      guard row.database == nil, row.current?.deployment != true, entry.filenames?.isEmpty != false
      else { return }
      steer(row, entry.text, queued: entry.id)
    } else {
      startTurn(row, input: entry.text, resume: false, queued: entry.id, fromDraft: false)
    }
  }

  func record(_ task: String, _ kind: String, _ title: String, _ detail: String) {
    guard let row = chats.first(where: { $0.turns.contains(where: { $0.id == task }) }) else {
      return
    }
    edit(row.id) { c in
      guard let index = c.turns.firstIndex(where: { $0.id == task }) else { return }
      let note = TurnNote(
        kind: kind, title: title, detail: detail, position: c.turns[index].steps.count)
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
        if !row.isDemo {
          let ok = try await self.runtime.call(
            "ai_agent_steer", ["taskId": .string(task), "text": .string(text)])
          guard ok.flag else { throw WorkError("当前步骤无法补充要求，可改为完成后发送。") }
        }
        self.record(task, "steer", "已补充要求", text)
        if queued == nil { self.edit(row.id) { if $0.draft == row.draft { $0.draft = "" } } }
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
      guard let approval, approval["callId"] == args["callId"] else { return }
      title = args["allow"]?.flag == true ? "已允许本次操作" : "已拒绝本次操作"
      detail =
        approval["summary"].text.isEmpty ? approval["command"].text : approval["summary"].text
    } else if method == "answer" {
      guard let question, question["questionId"] == args["questionId"] else { return }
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
    cardFailures[task] = nil
    if row.current?.deployment == true {
      if method == "cancel" { composeRuns[task]?.cancel() }
      return
    }
    if row.database != nil {
      decideDatabase(row, task: task, method: method, args: args)
      return
    }
    if row.isDemo {
      if method != "cancel" { record(task, method, title, detail) }
      demoDecision(method, args)
      return
    }
    deciding.insert(task)
    perform {
      defer { self.deciding.remove(task) }
      do {
        let ok = try await self.runtime.call(
          "ai_agent_" + method, args.merging(["taskId": .string(task)]) { _, new in new })
        guard ok.flag else { throw WorkError("请求已失效，请检查最新状态。") }
        if method != "cancel" { self.record(task, method, title, detail) }
        if remember && method == "answer" {
          let memory = ExtremeMemory(
            title: String(title.prefix(70)), content: title + "\n" + detail, scope: "global")
          do {
            try await self.runtime.call("extreme_memory_save", ["memory": try .encode(memory)])
          } catch { self.error = "回答已提交，保存记忆失败。" + error.localizedDescription }
        }
      } catch { self.cardFailures[task] = error.localizedDescription }
      await self.sync(task)
    }
  }
}
