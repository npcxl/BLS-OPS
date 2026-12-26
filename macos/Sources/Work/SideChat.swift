import SwiftUI

// Kept only while the inspector's conversation is open. This path uses
// ai_chat_stream with no SSH session, tools, main thread or memory context.
@MainActor @Observable final class SideThread {
  var turns = [Turn]()
  var draft = ""
  var pending: String?
  var notice = ""
  func history(_ prompt: String) -> [JSON] {
    let prior = turns.filter { $0.status == "success" }.suffix(10).flatMap { turn in
      [
        JSON.object(["role": "user", "content": .string(turn.prompt)]),
        .object(["role": "assistant", "content": .string(turn.answer)]),
      ]
    }
    return prior + [.object(["role": "user", "content": .string(prompt)])]
  }
  func send(_ store: Workspace) {
    let prompt = draft.trimmingCharacters(in: .whitespacesAndNewlines)
    guard pending == nil, !prompt.isEmpty else { return }
    guard !store.provider.isEmpty else {
      notice = "请先选择模型。"
      return
    }
    let id = UUID().uuidString
    let args: Args = [
      "taskId": .string(id), "messages": .array(history(prompt)),
      "providerId": .string(store.provider), "model": .string(store.model),
      "effort": .string(store.effort),
    ]
    draft = ""
    notice = ""
    pending = id
    turns.append(Turn(id: id, prompt: prompt, model: store.model))
    Task {
      do {
        let reply = try await store.runtime.call("ai_chat_stream", args)
        guard pending == id, turns.last?.id == id else { return }
        guard !reply["content"].text.isEmpty else { throw WorkError("未收到完整回复。") }
        turns[turns.count - 1].answer = reply["content"].text
        turns[turns.count - 1].status = "success"
        pending = nil
      } catch {
        guard pending == id else { return }
        recover()
        notice = error.localizedDescription
      }
    }
  }
  func delta(_ id: String, _ text: String) {
    guard pending == id, turns.last?.id == id else { return }
    turns[turns.count - 1].answer += text
  }
  func recover() {
    guard let id = pending, let last = turns.last, last.id == id else { return }
    pending = nil
    turns.removeLast()
    if draft.isEmpty {
      draft = last.prompt
    } else {
      turns.append(Turn(id: id, prompt: last.prompt, answer: "回复已中断", status: "interrupted"))
    }
    notice = "已停止，未完成的回复不会带入下一轮。"
  }
  func stop(_ store: Workspace) {
    guard let id = pending else { return }
    recover()
    Task { _ = try? await store.runtime.call("ai_chat_cancel", ["taskId": .string(id)]) }
  }
}
struct SideChat: View {
  let store: Workspace
  let owner: String
  @Bindable var thread: SideThread
  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      HStack {
        Text(store.model.isEmpty ? "选择模型" : store.model).font(.headline)
        Spacer()
        Button("关闭并清空", systemImage: "xmark.circle") {
          thread.stop(store)
          store.sideThreads[owner] = nil
          store.inspector = false
        }
        .labelStyle(.iconOnly)
        .buttonStyle(WorkHoverIconButtonStyle())
        .foregroundStyle(.secondary)
        .help("关闭并清空侧边聊天")
      }
      let scope = Text("仅发送这里最近 10 轮对话和新问题。不读取主对话，不执行命令。")
        .font(.callout).foregroundStyle(.secondary)
      if !thread.turns.isEmpty { scope }
      ScrollViewReader { proxy in
        ScrollView {
          LazyVStack(alignment: .leading, spacing: 13) {
            ForEach(thread.turns) { turn in
              Text(turn.prompt)
                .textSelection(.enabled)
                .padding(.horizontal, 13).padding(.vertical, 8)
                .background(Color(nsColor: WorkChatColor.prompt), in: .rect(cornerRadius: 16))
                .padding(.leading, 28)
                .frame(maxWidth: .infinity, alignment: .trailing)
              Text(turn.answer.isEmpty ? "正在思考…" : turn.answer).textSelection(.enabled)
              if !turn.active {
                Button("复制") { store.copyInChat(turn.answer) }.buttonStyle(.link)
              }
              Spacer(minLength: 0).frame(height: 2).id(turn.id)
            }
          }.frame(maxWidth: .infinity, alignment: .leading)
        }.overlay {
          if thread.turns.isEmpty { scope.multilineTextAlignment(.center).padding(.horizontal, 14) }
        }.onChange(of: thread.turns.last?.answer) { _, _ in
          if let id = thread.turns.last?.id { proxy.scrollTo(id, anchor: .bottom) }
        }
      }
      if !thread.notice.isEmpty { Text(thread.notice).font(.caption).foregroundStyle(.secondary) }
      HStack(alignment: .bottom, spacing: 8) {
        TextField("在这里提问…", text: $thread.draft, axis: .vertical)
          .textFieldStyle(.plain)
          .lineLimit(1...6)
          .multilineTextAlignment(.leading)
          .padding(.horizontal, 10)
          .padding(.vertical, 7)
          .background(RoundedRectangle(cornerRadius: 10).fill(Color(nsColor: .controlBackgroundColor)))
          .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.primary.opacity(0.12), lineWidth: 1))
          .onSubmit { thread.send(store) }
        if thread.pending != nil {
          Button("停止回复", systemImage: "stop.fill") { thread.stop(store) }
            .labelStyle(.iconOnly)
            .buttonStyle(WorkHoverIconButtonStyle(width: 28, height: 28, cornerRadius: 14))
            .help("停止回复")
        } else {
          let canSend = !thread.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
          Button("发送侧边消息", systemImage: "arrow.up") { thread.send(store) }
            .labelStyle(.iconOnly)
            .buttonStyle(WorkHoverIconButtonStyle(width: 28, height: 28, cornerRadius: 14))
            .disabled(!canSend)
            .help("发送  ↩")
        }
      }
    }.padding(16).onDisappear { thread.stop(store) }
  }
}
