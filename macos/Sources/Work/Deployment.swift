import SwiftUI

struct ComposeReview: Identifiable, Sendable {
  let id = UUID()
  let workspace, session, serverID, server, path: String
  let file: JSON
  let project: String
  let policy: String
  struct Action: Sendable {
    let name: String
    let arguments: String
  }
  static func matches(_ path: String) -> Bool {
    ["compose.yaml", "compose.yml", "docker-compose.yml", "docker-compose.yaml"].contains(
      (path as NSString).lastPathComponent.lowercased())
  }
  static func quote(_ text: String) -> String {
    "'" + text.replacingOccurrences(of: "'", with: "'\\''") + "'"
  }
  var command: String {
    "docker compose -p " + Self.quote(project) + " -f " + Self.quote(path)
  }
  func actions(pull: Bool, build: Bool) -> [Action] {
    var list = [Action(name: "核对服务清单", arguments: "config --services")]
    if pull { list.append(Action(name: "拉取镜像", arguments: "pull --ignore-buildable")) }
    if build { list.append(Action(name: "构建镜像", arguments: "build")) }
    list += [
      Action(name: "启动服务", arguments: "up -d --no-build"),
      Action(name: "核验运行状态", arguments: "ps --all --format '{{.Service}} {{.State}} {{.Health}}'"),
    ]
    return list
  }
  static func verify(_ output: String, expected: Set<String>) throws -> String {
    var seen = Set<String>()
    guard !expected.isEmpty else { throw WorkError("未取得服务清单，无法核验。") }
    for line in output.split(whereSeparator: \.isNewline) {
      let words = line.split(whereSeparator: \.isWhitespace).map(String.init)
      guard words.count >= 2, words[1] == "running", words.count < 3 || words[2] == "healthy"
      else { throw WorkError("有容器尚未就绪，请查看服务与监控。\n" + line) }
      seen.insert(words[0])
    }
    let missing = expected.subtracting(seen)
    guard missing.isEmpty else {
      throw WorkError("没有查到这些服务的容器：" + missing.sorted().joined(separator: "、"))
    }
    return "已核验 \(expected.count) 项服务的容器运行状态。"
  }
}

extension Workspace {
  func prepareCompose(_ path: String) {
    guard let row = chat, let endpoint = server, let sid = session,
      permission != "readonly", ComposeReview.matches(path), path.hasPrefix("/"),
      !path.contains(where: { $0.isNewline || $0.asciiValue == 0 }), row.current?.active != true,
      !loading.contains(row.id)
    else {
      error = "需要空闲的已连接服务器对话和写入权限。"
      return
    }
    let key = policyKey(row)
    loading.insert(row.id)
    perform {
      defer { self.loading.remove(row.id) }
      let file = try await self.runtime.call(
        "sftp_read_file", ["sessionId": .string(sid), "path": .string(path)])
      guard self.selected == row.id, self.session == sid, self.policyKey(row) == key else { return }
      guard file["path"].text == path, file["binary"] == false, !file["content"].text.isEmpty
      else { throw WorkError("请使用可直接读取的 Compose 文本文件，不支持指向其他路径的链接。") }
      let existing = self.composeProjects[row.id]?[path]
      self.composeReview = ComposeReview(
        workspace: row.id, session: sid, serverID: endpoint.id,
        server: endpoint.username + "@" + endpoint.host, path: path, file: file,
        project: existing ?? "bls-" + String(UUID().uuidString.lowercased().prefix(10)), policy: key
      )
    }
  }
  func runCompose(_ review: ComposeReview, pull: Bool, build: Bool) {
    guard let row = chat, row.id == review.workspace, row.current?.active != true,
      row.serverId == review.serverID, session == review.session, permission != "readonly",
      policyKey(row) == review.policy, !loading.contains(row.id), !uploading.contains(row.id)
    else {
      error = "任务、连接或权限发生变化，请重新生成部署计划。"
      return
    }
    composeReview = nil
    composeProjects[row.id, default: [:]][review.path] = review.project
    let actions = review.actions(pull: pull, build: build)
    var turn = Turn(
      prompt: "部署 " + review.path, started: Int64(Date().timeIntervalSince1970 * 1000),
      deployment: true)
    turn.steps = actions.enumerated().map { index, action in
      .object([
        "index": .int(Int64(index)), "summary": .string(action.name),
        "command": .string(review.command + " " + action.arguments), "state": "pending",
        "tool": "docker compose", "path": .string(review.path),
      ])
    }
    let task = turn.id
    let title = turn.prompt
    edit(row.id) {
      if $0.turns.isEmpty && $0.customTitle != true && ["新任务", "新聊天"].contains($0.title) {
        $0.title = String(title.prefix(42))
      }
      if let ref = uploads[row.id]?.reference, !ref.isEmpty {
        $0.draft = $0.draft.replacingOccurrences(of: ref + "\n", with: "")
      }
      $0.turns.append(turn)
    }
    record(task, "approve", "已确认部署", review.server + " · " + review.project)
    composeRuns[task] = Task {
      defer { composeRuns[task] = nil }
      var status = "failed"
      var summary = ""
      var expected = Set<String>()
      for (i, action) in actions.enumerated() {
        @MainActor func patch(_ changes: Args) {
          edit(row.id) { c in
            guard c.current?.id == task else { return }
            let n = c.turns.count - 1
            c.turns[n].steps[i] = .object(
              c.turns[n].steps[i].object.merging(changes) { _, new in new })
          }
        }
        patch(["state": "running"])
        do {
          try Task.checkCancellation()
          guard sessions[row.serverId] == review.session, permission != "readonly",
            policyKey(row) == review.policy
          else { throw WorkError("连接或操作权限已变化，后续步骤已停止。") }
          let current = try await runtime.call(
            "sftp_read_file", ["sessionId": .string(review.session), "path": .string(review.path)])
          guard review.file == current else { throw WorkError("Compose 文件已改变，请重新审阅。") }
          try Task.checkCancellation()
          guard sessions[row.serverId] == review.session, policyKey(row) == review.policy else {
            throw WorkError("连接或操作权限已变化。")
          }
          let result = try await runtime.call(
            "ssh_exec",
            [
              "sessionId": .string(review.session),
              "command": .string(review.command + " " + action.arguments), "timeoutMs": 120000,
            ])
          let stdout = result["stdout"].text
          let stderr = result["stderr"].text
          patch([
            "stdout": .string(String(stdout.suffix(32768))),
            "stderr": .string(String(stderr.suffix(32768))), "exitCode": result["exit_code"],
            "truncated": .bool(
              result["truncated"].flag || stdout.count > 32768 || stderr.count > 32768),
          ])
          guard result["exit_code"] == 0 else {
            throw WorkError(action.name + "未成功，请查看命令输出并核实远端状态。")
          }
          if i == 0 {
            expected = Set(stdout.split(whereSeparator: \.isNewline).map(String.init))
            guard !expected.isEmpty, !result["truncated"].flag else {
              throw WorkError("未获取完整服务清单，已停止。")
            }
          } else if i == actions.count - 1 {
            guard !result["truncated"].flag else { throw WorkError("状态输出不完整，未通过核验。") }
            summary = try ComposeReview.verify(stdout, expected: expected)
            status = "success"
          }
          patch(["state": "success"])
          if Task.isCancelled && status != "success" { throw CancellationError() }
        } catch {
          status = Task.isCancelled ? "cancelled" : "failed"
          summary = Task.isCancelled ? "已停止后续步骤。正在执行的远端操作可能已生效，请先核实。" : error.localizedDescription
          if !Task.isCancelled { patch(["state": "failed"]) }
          break
        }
      }
      edit(row.id) { c in
        guard c.current?.id == task else { return }
        let n = c.turns.count - 1
        c.turns[n].answer = summary
        c.turns[n].status = status
        c.turns[n].finished = Int64(Date().timeIntervalSince1970 * 1000)
        for i in c.turns[n].steps.indices {
          var step = c.turns[n].steps[i].object
          if step["state"] == "pending" || step["state"] == "running" { step["state"] = "skipped" }
          c.turns[n].steps[i] = .object(step)
        }
      }
      if row.id != selected { unread.insert(row.id) }
      if status == "success" { advance(row.id) } else { autoQueue.remove(row.id) }
    }
  }
}
struct ComposeReviewSheet: View {
  let store: Workspace
  let review: ComposeReview
  @State var pull = true
  @State var build = false
  @State var checked = false
  @Environment(\.dismiss) var dismiss
  var body: some View {
    VStack(alignment: .leading, spacing: 11) {
      Text("确认部署计划").font(.title2.bold())
      LabeledContent("服务器", value: review.server)
      LabeledContent("项目", value: review.project)
      Text(review.path).font(.callout.monospaced()).textSelection(.enabled)
      ScrollView([.vertical, .horizontal]) {
        Text(review.file["content"].text).font(.body.monospaced()).textSelection(.enabled).padding(
          8)
      }.background(Color(nsColor: .textBackgroundColor))
      HStack {
        Toggle("拉取镜像", isOn: $pull)
        Toggle("构建镜像", isOn: $build)
      }
      ForEach(review.actions(pull: pull, build: build), id: \.name) { step in
        LabeledContent(step.name, value: step.arguments).font(.callout.monospaced())
      }
      Text("使用上述项目名称在原目录运行。可能创建或替换容器、挂载宿主目录、发布端口。失败不会自动回滚。请先核实镜像、环境文件和挂载权限。").foregroundStyle(
        .orange)
      Toggle("我已核对目标和配置，允许执行以上步骤", isOn: $checked)
      HStack {
        Spacer()
        Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
        Button("部署并核验") {
          store.runCompose(review, pull: pull, build: build)
          dismiss()
        }.buttonStyle(.borderedProminent).disabled(!checked)
      }
    }.padding(22).frame(width: 660, height: 650)
      .onChange(of: pull) { checked = false }.onChange(of: build) { checked = false }
  }
}
