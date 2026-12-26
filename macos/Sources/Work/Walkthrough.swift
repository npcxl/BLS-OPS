import SwiftUI

// Opt-in, memory-only fixture. No runtime, SSH, model, filesystem or settings
// calls are made by the walkthrough. The live and sample turns share views.
extension Workspace {
  func startDemo() {
    if !isDemo { previousChat = selected }
    discardDemo()
    let probe = JSON.object([
      "summary": "检查磁盘占用与日志目录", "tool": "run_shell", "state": "success",
      "command": "df -h / && du -sh /var/log/nginx",
      "stdout": "/dev/vda1   80G   68G   12G   85%   /\n8.0G    /var/log/nginx",
      "exitCode": 0, "elapsedMs": 318, "risk": "read", "category": "executed",
    ])
    let first = Turn(
      prompt: "检查一下磁盘，最近空间下降很快。",
      answer: "根分区已用 **85%**，还剩 **12 GB**。Nginx 日志占了 8 GB，建议先检查轮转策略，保留最近 14 天的访问记录。",
      status: "success", steps: [probe],
      outcome: .object([
        "level": "verified", "reason": "已核对磁盘与目录大小",
        "evidence": .array(["/dev/vda1  85%", "/var/log/nginx  8.0G"]),
      ]), model: "本地演示")
    let second = Turn(
      prompt: "帮我配置日志轮转，改之前让我确认。", answer: "先确认保留时间，再预览变更。", status: "waiting", model: "本地演示")
    let row = ExtremeWorkspace(
      id: "local-walkthrough", title: "磁盘巡检与日志轮转", serverId: "", turns: [first, second])
    chats.insert(row, at: 0)
    choose(row.id)
    inspector = false
    demoQuestion()
  }
  func discardDemo() {
    demoTask?.cancel()
    if let c = chats.first(where: \.isDemo) {
      for turn in c.turns { snapshots[turn.id] = nil }
      servicePanels = servicePanels.filter { $0.key.owner != c.id }
      readingPositions[c.id] = nil
      expandedRows[c.id] = nil
      releaseTools(c.id)
      chats.removeAll(where: \.isDemo)
      autoQueue.remove(c.id)
      media[c.id] = nil
      unread.remove(c.id)
    }
  }
  func exitDemo() {
    discardDemo()
    inspector = false
    choose(chats.contains(where: { $0.id == previousChat }) ? previousChat : chats.first?.id ?? "")
  }
  func demoQuestion() {
    demoSnapshot(
      question: .object([
        "questionId": .string(UUID().uuidString), "question": "希望保留多少天的 Nginx 日志？",
        "kind": "single", "allowCustom": true,
        "options": .array([
          .object(["id": "14", "label": "14 天（推荐）"]), .object(["id": "30", "label": "30 天"]),
          .object(["id": "7", "label": "7 天"]),
        ]),
      ]))
  }
  func demoSnapshot(
    question: JSON? = nil, approval: JSON? = nil, status: String = "waiting", answer: String? = nil,
    result: JSON? = nil, steps: [JSON]? = nil
  ) {
    guard let index = chats.firstIndex(where: \.isDemo), var turn = chats[index].current else {
      return
    }
    let done = status == "success" && result?["level"] == "verified"
    let plan: JSON = .object([
      "revision": 1, "summary": "轮转策略",
      "steps": .array([
        .object(["title": "确认日志保留周期", "state": question == nil ? "done" : "waiting"]),
        .object([
          "title": "备份并调整轮转配置", "state": done ? "done" : approval != nil ? "waiting" : "pending",
        ]),
        .object(["title": "验证配置", "state": done ? "done" : "pending"]),
      ]),
    ])
    turn.status = status
    turn.outcome = result
    if let answer { turn.answer = answer }
    if let steps { turn.steps = steps }
    if turn.notes?.first?.kind == "answer" || question != nil { turn.plan = plan }
    turn.usage = .object(["used": 2850, "budget": 128000])
    let snap = AgentSnapshot(
      taskId: turn.id, status: status, content: turn.answer, cwd: "/etc/logrotate.d",
      server: "演示服务器", sessionId: "", updatedAt: Int64(Date().timeIntervalSince1970 * 1000),
      error: nil, steps: turn.steps, pendingApproval: approval, pendingQuestion: question,
      plan: turn.plan, context: turn.usage, serviceLists: nil, outcome: result, model: "本地演示",
      runtimePhase: nil)
    snapshots[turn.id] = snap
    chats[index].turns[chats[index].turns.count - 1] = turn
    if status == "success" { advance(chats[index].id) }
  }
  func demoDecision(_ method: String, _ args: Args) {
    demoTask?.cancel()
    if method == "cancel" {
      demoSnapshot(status: "cancelled", answer: "演示已停止，没有连接服务器。")
      return
    }
    if method == "answer" {
      let days = chat?.current?.notes?.last?.detail ?? ""
      let count = Int(days.prefix(while: { $0.isNumber })) ?? 14
      demoSnapshot(
        approval: .object([
          "callId": .string(UUID().uuidString), "risk": "write", "deadline": 0,
          "summary": "调整 Nginx 日志轮转策略",
          "command": .string("daily\nrotate \(count)\ncompress"), "impact": "仅演示配置预览，不会修改服务器。",
          "tool": "write_file", "path": "/etc/logrotate.d/nginx", "cwd": "/etc/logrotate.d",
          "backupPath": "/etc/logrotate.d/nginx.bak", "rollback": "从 nginx.bak 恢复原配置",
          "changeId": "sample",
        ]),
        answer: "这是计划写入的配置片段。请核对保留天数和备份位置。")
      return
    }
    guard args["allow"]?.flag == true else {
      demoSnapshot(
        status: "success", answer: "已保留原配置，未执行写入。",
        result: .object(["level": "partial", "reason": "你拒绝了配置变更。"]))
      return
    }
    demoProgress(approval: true)
  }
  func demoSend(
    _ row: ExtremeWorkspace, input: String, resume: Bool, queued: String?, fromDraft: Bool
  ) {
    guard row.isDemo else { return }
    if resume && row.current?.plan != nil {
      demoQuestion()
      return
    }
    edit(row.id) {
      if !resume { $0.turns.append(Turn(prompt: input, model: "本地演示")) }
      if fromDraft {
        $0.draft = ""
        $0.draftContext?.references = []
      }
    }
    accepted(row.id, queued)
    demoProgress(approval: false)
  }
  func demoProgress(approval: Bool) {
    demoTask?.cancel()
    let preview =
      chats.first(where: \.isDemo)?.current?.notes?.last(where: { $0.kind == "answer" })?.detail
      ?? "14 天"
    let check: JSON = .object([
      "tool": "run_shell", "command": "logrotate --debug /etc/logrotate.d/nginx",
      "summary": "检查轮转策略", "state": "running",
    ])
    demoSnapshot(status: "running", answer: "正在核对配置…", steps: [check])
    demoTask = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(3)) } catch { return }
      var step = check.object
      step["state"] = "success"
      step["exitCode"] = 0
      step["elapsedMs"] = 212
      step["stdout"] = "reading config file nginx\nHandling 1 logs"
      let report =
        approval ? "模拟变更与检查已完成。保留周期为 **" + preview + "**。" : "这是本地预设的检查结果。要执行自己的请求，请退出演示，选择服务器和模型。"
      self?.demoSnapshot(
        status: "success",
        answer: report + "\n```sh\nlogrotate --debug /etc/logrotate.d/nginx\n```",
        result: .object([
          "level": "verified", "reason": "模拟检查通过", "evidence": .array(["exit 0 · Handling 1 logs"]),
        ]), steps: [.object(step)])
    }
  }
}

struct DemoInspector: View {
  let store: Workspace
  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 16) {
        Label("本地演示", systemImage: "play.rectangle").font(.headline)
        Text("此对话没有连接服务器。退出演示后可以在真实任务中使用检查器。").foregroundStyle(.secondary)
        if let turn = store.inspectedTurn { TurnDetails(turn: turn) }
      }.frame(maxWidth: .infinity, alignment: .leading).padding(18)
    }
  }
}

extension Workspace {
  func startServiceDemo() {
    if !isDemo { previousChat = selected }
    discardDemo()
    let timestamp = Int64(Date().timeIntervalSince1970 * 1000)
    let first = Turn(
      prompt: "检查 Nginx 配置",
      answer: "**检查完成**\n\n配置文件位于 `/etc/nginx/nginx.conf`，建议先检查错误日志。\n\n- 查看进程状态\n- 核实端口和配置",
      status: "success", model: "本地演示", started: timestamp)
    var next = Turn(
      prompt: "查看所有服务", answer: "以上为本地样例，可筛选状态或查看服务详情。", status: "success", model: "本地演示",
      started: timestamp)
    let units = [
      "nginx.service", "orbit-worker.service", "redis.service", "postgresql.service",
      "sshd.service", "cron.service", "systemd-timesyncd.service", "docker.service", "api.service",
    ]
    let items: [JSON] = units.enumerated().map { i, name in
      var value: Args = [
        "serviceId": .string("sample-" + String(i)), "kind": "systemd", "name": .string(name),
        "summary": i == 1 ? "服务进程异常退出，等待核验" : "active · running",
        "status": i == 1 ? "failed" : "running", "statusText": i == 1 ? "失败" : "运行中",
        "serverName": "演示服务器", "sessionId": "", "fromHistory": true,
        "evidence": .array(["systemctl show"]),
        "target": .object(["kind": "systemd", "unit": .string(name)]),
      ]
      if i == 0 {
        value["ports"] = .array(["80/tcp", "443/tcp"])
        value["configPaths"] = .array(["/etc/nginx/nginx.conf"])
      }
      return .object(value)
    }
    next.upsertServiceList(
      .object(["listId": "sample", "title": "系统服务", "serverName": "演示服务器", "items": .array(items)]))
    let row = ExtremeWorkspace(
      id: "local-walkthrough", title: "系统服务巡检", serverId: "", turns: [first, next])
    chats.insert(row, at: 0)
    choose(row.id)
    inspector = false
  }
}
