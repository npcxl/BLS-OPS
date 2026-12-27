import SwiftUI

struct DeliveryDraft {
  static let types = [
    ("smtp", "邮件 · SMTP"), ("dingtalk", "钉钉机器人"), ("wecom", "企业微信群机器人"), ("webhook", "自定义 Webhook"),
    ("sms", "短信 API"), ("twilio", "Twilio SMS"),
  ]
  var kind = "dingtalk", name = "", endpoint = "", secret = "", recipient = "", sender = ""
  var includeIP = false
  init(_ type: String = "dingtalk", mail: JSON = .null) {
    kind = type
    if kind == "smtp" {
      endpoint = mail["host"].text
      recipient = mail["recipient"].text
      sender = mail["sender"].text
      includeIP = mail["includeIp"].flag
    }
  }
  var ready: Bool {
    if kind == "smtp" { return ![endpoint, recipient, sender, secret].contains("") }
    if kind == "twilio" && [secret, sender].contains("") { return false }
    if ["sms", "twilio"].contains(kind) && recipient.isEmpty { return false }
    return !name.isEmpty && !endpoint.isEmpty
  }
  func args(_ action: String) -> Args {
    func clean(_ s: String) -> JSON { .string(s.trimmingCharacters(in: .whitespacesAndNewlines)) }
    if kind == "smtp" {
      let config: JSON = .object([
        "host": clean(endpoint), "sender": clean(sender), "recipient": clean(recipient),
        "includeIp": .bool(includeIP),
      ])
      return [
        "action": .string(action), "settings": action == "save" ? config : .null,
        "password": action == "save" ? .string(secret) : .null,
      ]
    }
    return [
      "input": .object([
        "kind": .string(kind), "name": clean(name), "endpoint": clean(endpoint),
        "recipient": clean(recipient), "sender": clean(sender),
        "secret": kind == "wecom" ? "" : clean(secret),
      ])
    ]
  }
}

struct DeliveryPicker: View {
  let channels: [JSON]
  @Binding var selected: Set<String>
  var body: some View {
    let enabled = channels.filter { $0["enabled"] == 1 || $0["enabled"].flag }
    let available = Set(enabled.map { $0["id"].text })
    ForEach(Array(enabled.enumerated()), id: \.offset) { _, route in
      let id = route["id"].text
      Toggle(
        route["name"].text,
        isOn: Binding(
          get: { selected.contains(id) },
          set: { on in
            selected.formIntersection(available)
            if on { selected.insert(id) } else { selected.remove(id) }
          }))
    }
    if enabled.isEmpty { Text("请先在安全中心启用通知渠道。").foregroundStyle(.secondary) }
    if !selected.isSubset(of: available) {
      Button("移除失效渠道") { selected.formIntersection(available) }
    }
  }
}

struct NotificationChannels: View {
  let store: Workspace
  @State private var draft = DeliveryDraft()
  @State private var page = 0
  @State private var busy = false
  @State private var notice = ""
  @State private var error = ""
  @State private var records: [JSON] = []
  @State private var pending: Command?
  @State private var preview: JSON?
  private struct Command: Identifiable {
    let id = UUID()
    let item: JSON
    let action: String
    var title: String {
      ["test": "发送测试通知", "disable": "停用渠道", "enable": "启用渠道", "remove": "移除渠道", "save": "保存邮件配置"][
        action] ?? action
    }
    var detail: String {
      if action == "test" { return "将真实发送一条通知，短信可能产生费用。" }
      if action == "enable" { return "启用后可在任务中选择此渠道。" }
      if action == "save" { return "变更配置会关闭原有邮件订阅并取消待发邮件，请重新授权。" }
      return "将取消此渠道待发送的通知并移除值守订阅。"
    }
  }
  var channels: [JSON] { store.security["channels"].list }
  var mail: JSON { store.security["mail"] }
  private func choose(_ kind: String) {
    draft = DeliveryDraft(kind, mail: mail)
    preview = nil
    notice = ""
    error = ""
    page = 2
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      HStack {
        Picker("通知渠道", selection: $page) {
          Text("已接入 · \(channels.count)").tag(0)
          Text("投递记录").tag(1)
          if page == 2 { Text("添加渠道").tag(2) }
        }.labelsHidden().pickerStyle(.segmented).fixedSize()
        Spacer()
        if busy { ProgressView().controlSize(.small) }
        if page != 2 { Button("添加渠道", systemImage: "plus") { choose("dingtalk") } }
      }
      if !error.isEmpty { WorkIssue(error).textSelection(.enabled) }
      if !notice.isEmpty { Text(notice).foregroundStyle(.secondary) }
      switch page {
      case 0: connected
      case 1: history
      default: editor
      }
    }
    .frame(maxWidth: 760, maxHeight: .infinity, alignment: .topLeading)
    .disabled(busy)
    .onChange(of: page) { old, _ in
      if old == 2 {
        draft = DeliveryDraft()
        preview = nil
      }
      error = ""
    }
    .alert(
      pending?.title ?? "",
      isPresented: Binding(get: { pending != nil }, set: { if !$0 { pending = nil } }),
      presenting: pending
    ) { cmd in
      Button("取消", role: .cancel) {}
      Button(cmd.title, role: ["disable", "remove"].contains(cmd.action) ? .destructive : nil) {
        perform(cmd)
      }
    } message: { cmd in
      Text(cmd.item["name"].text + "\n" + cmd.detail)
    }
  }
  private var connected: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text("通知仅包含摘要，不发送原始日志、指令或模型回复。邮件中的来源 IP 默认脱敏。").foregroundStyle(.secondary)
      if channels.isEmpty {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 180))]) {
          ForEach(DeliveryDraft.types, id: \.0) { key, title in
            Button {
              choose(key)
            } label: {
              Text(title).frame(maxWidth: .infinity)
            }.controlSize(.large)
          }
        }
      } else {
        List(Array(channels.enumerated()), id: \.offset) { _, item in
          let kind = item["kind"].text
          let enabled = item["enabled"] == 1 || item["enabled"].flag
          HStack {
            VStack(alignment: .leading) {
              Text(item["name"].text).fontWeight(.medium)
              Text(
                (DeliveryDraft.types.first { $0.0 == kind }?.1 ?? kind)
                  + (enabled ? " · 已启用" : " · 已停用")
              ).foregroundStyle(.secondary)
            }
            Spacer()
            if kind == "smtp" {
              Button("管理邮件") { choose("smtp") }
            } else {
              Button("发送测试通知") { pending = Command(item: item, action: "test") }.disabled(!enabled)
              Button(enabled ? "停用" : "启用") {
                pending = Command(item: item, action: enabled ? "disable" : "enable")
              }
              Button("移除", role: .destructive) { pending = Command(item: item, action: "remove") }
            }
          }.padding(.vertical, 5)
        }.listStyle(.plain)
      }
    }
  }

  private var history: some View {
    List(Array(records.enumerated()), id: \.offset) { _, record in
      VStack(alignment: .leading, spacing: 4) {
        HStack {
          if let stamp = Double(record["time"].text) {
            Text(Date(timeIntervalSince1970: stamp / 1000).formatted())
          }
          Text(record["channel"].text).fontWeight(.medium)
          Text(record["phase"].text)
          Spacer()
          let state = record["status"].text
          Text(
            ([
              "accepted": "已受理", "queued": "等待中", "failed": "失败", "cancelled": "已取消",
              "sending": "发送中",
            ][state] ?? state) + " · " + record["attempts"].text)
        }
        Text(record["event"].text + " " + record["reason"].text).foregroundStyle(.secondary)
          .textSelection(.enabled)
      }
    }.listStyle(.plain)
      .overlay {
        if records.isEmpty && error.isEmpty { Text("暂无投递记录").foregroundStyle(.secondary) }
      }
      .task {
        while !Task.isCancelled {
          do {
            records = try await store.runtime.call("notification_channels")["entries"].list
            error = ""
          } catch { if !Task.isCancelled { self.error = error.localizedDescription } }
          do { try await Task.sleep(for: .seconds(8)) } catch { return }
        }
      }
  }

  private var editor: some View {
    Form {
      Picker("接收方式", selection: Binding(get: { draft.kind }, set: choose)) {
        ForEach(DeliveryDraft.types, id: \.0) { key, title in Text(title).tag(key) }
      }
      if draft.kind == "smtp" {
        email
      } else {
        WorkFormField("渠道名称", text: $draft.name)
        WorkFormSecureField(
          draft.kind == "twilio" ? "Account SID" : "HTTPS Webhook / API", text: $draft.endpoint)
        if draft.kind != "wecom" {
          WorkFormSecureField(
            draft.kind == "twilio"
              ? "Auth Token" : draft.kind == "dingtalk" ? "加签密钥（可选）" : "Bearer Token（可选）",
            text: $draft.secret)
        }
        if draft.kind == "twilio" { WorkFormField("发送号码（国际格式）", text: $draft.sender) }
        if ["twilio", "sms"].contains(draft.kind) {
          WorkFormSecureField("接收号码（国际格式）", text: $draft.recipient)
        }
        if draft.kind == "webhook" { Text("POST { id, title, message, source } · Idempotency-Key") }
        if draft.kind == "sms" { Text("适用于接收 JSON 的短信网关 · POST { to, message, id }") }
        Text("地址和密钥保存在本机凭据管理器，仅支持公网 HTTPS。保存不会发送消息。").foregroundStyle(.secondary)
        Button("保存渠道") { perform(nil) }.disabled(!draft.ready)
      }
    }.formStyle(.grouped)
  }

  @ViewBuilder private var email: some View {
    WorkFormField("SMTP 服务器", text: $draft.endpoint)
    WorkFormField("发件邮箱与登录账号", text: $draft.sender)
    WorkFormSecureField("密码或授权码", text: $draft.secret)
    WorkFormField("收件邮箱", text: $draft.recipient)
    Toggle("在安全告警邮件中显示完整来源 IP", isOn: $draft.includeIP)
    HStack {
      if mail != .null {
        let saved: JSON = .object(["name": mail["recipient"], "kind": "smtp"])
        Button("移除邮件配置", role: .destructive) { pending = Command(item: saved, action: "remove") }
        Button("发送测试邮件") { pending = Command(item: saved, action: "test") }
      }
      Spacer()
      Button("保存邮件配置") {
        pending = Command(
          item: .object(["name": .string(draft.endpoint + " · " + draft.recipient), "kind": "smtp"]
          ), action: "save")
      }.disabled(!draft.ready)
    }
    Button("预览测试邮件") {
      Task {
        do {
          preview = try await store.runtime.call("security_mail_preview", ["incidentId": .null])
        } catch { self.error = error.localizedDescription }
      }
    }
    if let preview {
      Text(preview["subject"].text).fontWeight(.medium)
      Text(Self.plainMail(preview["html"].text)).textSelection(.enabled)
    }
  }

  static func plainMail(_ html: String) -> String {
    html.replacingOccurrences(
      of: #"(?is)<(?:head|style|script)\b.*?</(?:head|style|script)>"#, with: "",
      options: .regularExpression
    )
    .replacingOccurrences(
      of: #"(?i)</(?:tr|p|div|h\d)>|<br\s*/?>"#, with: "\n", options: .regularExpression
    )
    .replacingOccurrences(of: "<[^>]+>", with: " ", options: .regularExpression)
    .replacingOccurrences(of: "&nbsp;", with: " ").replacingOccurrences(of: "&lt;", with: "<")
    .replacingOccurrences(of: "&gt;", with: ">").replacingOccurrences(of: "&amp;", with: "&")
    .components(separatedBy: .newlines).map { $0.trimmingCharacters(in: .whitespaces) }
    .filter { !$0.isEmpty }.joined(separator: "\n")
  }

  private func perform(_ command: Command?) {
    guard !busy else { return }
    busy = true
    notice = ""
    error = ""
    Task {
      defer { busy = false }
      do {
        if let command {
          if command.item["kind"] == "smtp" {
            try await store.runtime.call("security_mail", draft.args(command.action))
            draft = DeliveryDraft()
            page = 0
          } else {
            try await store.runtime.call(
              "notification_action", ["id": command.item["id"], "action": .string(command.action)])
          }
          notice = command.action == "test" ? "服务已受理测试请求，请核对接收端。" : "渠道状态已更新"
        } else {
          try await store.runtime.call("notification_create", draft.args("create"))
          draft = DeliveryDraft()
          page = 0
          notice = "渠道已添加。请在值守或自动化任务中勾选。"
        }
        try await store.counts()
      } catch { self.error = error.localizedDescription }
    }
  }
}
