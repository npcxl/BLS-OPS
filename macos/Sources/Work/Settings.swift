import LocalAuthentication
import SwiftUI

struct SettingsView: View {
  @Bindable var store: Workspace
  @AppStorage("touchID") var biometric = false
  @AppStorage("appearance") var appearance = "system"
  @AppStorage("followLatest") var followLatest = true
  @AppStorage("replyFontSize") var replyFontSize = 14
  @AppStorage("sendQueue") var queue = true
  @AppStorage("collapsePlans") var collapsed = true
  @AppStorage("showInternal") var detailed = false
  @AppStorage("replyLanguage") var language = "auto"
  @AppStorage("approvalTimeout") var approvalTimeout = 300
  @AppStorage("commandTimeout") var commandTimeout = 600
  @State var issue = ""
  var body: some View {
    if !store.ready {
      Text("请先解锁主窗口")
    } else {
      TabView {
        ModelsSettings(store: store).tabItem { Label("模型", systemImage: "cpu") }
        Form {
          Picker("运行中发送", selection: $queue) {
            Text("完成后发送").tag(true)
            Text("补充给当前任务").tag(false)
          }
          Picker("回复语言", selection: $language) {
            Text("跟随界面").tag("auto")
            Text("中文").tag("zh")
            Text("English").tag("en")
          }
          Toggle("跟随最新回复", isOn: $followLatest).help("向上阅读时暂停，点击回到底部恢复")
          Stepper("正文字号 · \(replyFontSize)", value: $replyFontSize, in: 12...22)
          Toggle("默认收起计划", isOn: $collapsed)
          Toggle("显示内部纠错步骤", isOn: $detailed)
          Picker("审批超时", selection: $approvalTimeout) {
            Text("1 分钟").tag(60)
            Text("5 分钟").tag(300)
            Text("15 分钟").tag(900)
            Text("不超时").tag(0)
          }
          Stepper(
            "命令超时 · \(commandTimeout / 60) 分钟", value: $commandTimeout, in: 60...3600, step: 60)
        }.formStyle(.grouped).tabItem {
          Label("对话", systemImage: "bubble.left.and.text.bubble.right")
        }
        GitSettings(store: store).tabItem { Label("Git 密钥", systemImage: "key") }
        Permissions(store: store).tabItem { Label("权限与备份", systemImage: "lock.shield") }
        Form {
          Picker("外观", selection: $appearance) {
            Text("跟随系统").tag("system")
            Text("浅色").tag("light")
            Text("深色").tag("dark")
          }
          Toggle(
            "启动时要求 Touch ID",
            isOn: Binding(
              get: { biometric },
              set: { wanted in
                Task {
                  do {
                    if try await LAContext().evaluatePolicy(
                      .deviceOwnerAuthenticationWithBiometrics, localizedReason: "修改 BLS Work 解锁选项")
                    {
                      biometric = wanted
                      issue = ""
                    }
                  } catch { issue = error.localizedDescription }
                }
              }))
          WorkIssue(issue)
        }.formStyle(.grouped).tabItem { Label("通用", systemImage: "gearshape") }
      }.padding()
    }
  }
}
struct ModelsSettings: View {
  let store: Workspace
  var preset: ProviderPreset? = nil
  var existing: String? = nil
  var selectAfterSave = false
  @State private var name = ""
  @State private var url = ""
  @State private var model = ""
  @State private var key = ""
  @State private var id = ""
  @State private var feedback = ""
  @State private var saved: JSON = .null
  @State private var catalog = [String]()
  @State private var busy = false
  @State private var removing = false
  @State private var timeout = 120
  @State private var tokens = 4096
  var valid: Bool {
    !model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      && !url.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      && (1...3600).contains(timeout) && tokens > 0
  }
  var body: some View {
    Form {
      Section("OpenAI 兼容服务") {
        Picker("配置", selection: $id) {
          Text("添加模型…").tag("")
          ForEach(store.providers) { p in Text(p.name + (p.is_default ? "（默认）" : "")).tag(p.id) }
        }.onChange(of: id) { _, v in load(v) }
        TextField("名称", text: $name)
        TextField("基础 URL", text: $url, prompt: Text("https://…/v1")).onChange(of: url) { _, new in
          if new != saved["base_url"].text && new != preset?.url { catalog = [] }
        }
        SecureField("API 密钥", text: $key, prompt: Text(id.isEmpty ? "仅保存在本机加密凭据库" : "留空保留已有密钥"))
        LabeledContent("模型 ID") {
          ModelIDField(value: $model, options: catalog)
          Button("获取列表") { fetch() }.disabled(url.isEmpty)
        }
        DisclosureGroup("高级参数") {
          TextField("请求超时（秒）", value: $timeout, format: .number.grouping(.never))
          if !(1...3600).contains(timeout) {
            Text("请求超时需在 1 到 3600 秒之间。").foregroundStyle(.secondary)
          }
          TextField("最大输出 Token", value: $tokens, format: .number.grouping(.never))
          if tokens <= 0 { Text("最大输出 Token 必须大于零。").foregroundStyle(.secondary) }
        }
      }
      Section {
        HStack {
          if !id.isEmpty {
            Button("删除", role: .destructive) { removing = true }
          }
          Spacer()
          Button("测试当前配置") { test() }.disabled(!valid)
          Button("保存并设为默认") { save() }.buttonStyle(.borderedProminent).disabled(
            !valid || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        if busy { ProgressView().controlSize(.small) }
        if !feedback.isEmpty { Text(feedback).font(.callout).textSelection(.enabled) }
      }
    }.formStyle(.grouped).disabled(busy).onAppear {
      if let preset {
        name = preset.name
        url = preset.url
        model = preset.models.first ?? ""
        catalog = preset.models
      } else if let existing {
        id = existing
      } else if id.isEmpty && !store.provider.isEmpty {
        id = store.provider
      }
    }
    .alert("删除此模型配置和密钥？", isPresented: $removing) {
      Button("取消", role: .cancel) {}
      Button("删除", role: .destructive) { remove() }
    } message: {
      Text("删除后，使用此提供方的对话和自动化任务需要重新选择模型。")
    }
  }
  func work(_ operation: @escaping @MainActor () async throws -> Void) {
    guard !busy else { return }
    busy = true
    feedback = ""
    Task {
      defer { busy = false }
      do { try await operation() } catch { feedback = error.localizedDescription }
    }
  }
  func load(_ id: String) {
    key = ""
    feedback = ""
    saved = .null
    name = ""
    model = ""
    url = ""
    catalog = []
    timeout = 120
    tokens = 4096
    guard !id.isEmpty else { return }
    work {
      let p = try await store.runtime.call("ai_provider_get", ["id": .string(id)])
      guard p["id"].text == id else { throw WorkError("提供方不存在。") }
      saved = p
      name = p["name"].text
      model = p["model"].text
      url = p["base_url"].text
      catalog = p["model_ids"].list.map(\.text)
      timeout = Int(p["timeout_seconds"].text) ?? 120
      tokens = Int(p["max_output_tokens"].text) ?? 4096
    }
  }
  func request() throws -> JSON {
    if !id.isEmpty && saved["id"].text != id { throw WorkError("无法取得原配置，请重新选择提供方。") }
    if (id.isEmpty || url != saved["base_url"].text)
      && key.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    {
      throw WorkError("新建或更改基础 URL 时请填写对应服务的 API 密钥。")
    }
    let caps = saved["capability_override"]
    return .object([
      "id": id.isEmpty ? .null : .string(id), "name": .string(name),
      "base_url": .string(url),
      "provider_kind": id.isEmpty ? "openai_compatible" : saved["provider_kind"],
      "api_key": .string(key), "model": .string(model), "enabled": true, "is_default": true,
      "timeout_seconds": .int(Int64(timeout)), "max_output_tokens": .int(Int64(tokens)),
      "context_window": caps["context_window"], "context_budgets": caps["budgets"],
      "reasoning_efforts": caps["efforts"], "supports_image": caps["supports_image"],
      "supports_video": caps["supports_video"],
      "allow_insecure_http": .bool(
        url == saved["base_url"].text && saved["allow_insecure_http"].flag),
    ])
  }
  func fetch() {
    work {
      let args = try request()
      catalog = try await store.runtime.call(
        "ai_provider_models",
        [
          "id": args["id"], "baseUrl": args["base_url"], "apiKey": args["api_key"],
          "allowInsecureHttp": args["allow_insecure_http"],
        ]
      ).list.map(\.text)
      feedback = "已获取 \(catalog.count) 个模型"
      if model.isEmpty, let first = catalog.first { model = first }
      if !id.isEmpty { try await store.refresh() }
    }
  }
  func test() {
    work {
      let response = try await store.runtime.call(
        "ai_provider_test_draft", ["request": try request()])
      feedback =
        response["ok"].flag
        ? "连接成功 · " + response["latency_ms"].text + " ms" : response["message"].text
    }
  }
  func save() {
    work {
      let provider = try await store.runtime.call("ai_provider_save", ["request": try request()])
      key = ""
      saved = provider
      try await store.refresh()
      id = provider["id"].text
      store.provider = id
      store.model = provider["model"].text
      if let chat = store.chat, !chat.isDemo, chat.current?.active != true,
        selectAfterSave || chat.modelChoice?.provider == id || chat.modelChoice == nil
      {
        store.saveChoice()
      }
      feedback = "已保存并设为默认"
    }
  }
  func remove() {
    work {
      guard
        !store.chats.contains(where: {
          $0.modelChoice?.provider == id && $0.current?.active == true
        })
      else { throw WorkError("仍有任务在使用此模型，请先结束任务。") }
      try await store.runtime.call("ai_provider_delete", ["id": .string(id), "deleteSecret": true])
      key = ""
      id = ""
      try await store.refresh()
    }
  }
}
struct GitSettings: View {
  let store: Workspace
  @State var sid = ""
  @State var repo = ""
  @State var username = ""
  @State var ssh = ""
  @State var token = ""
  @State var feedback = ""
  @State var grants = [JSON]()
  var body: some View {
    Form {
      Picker("服务器", selection: $sid) { ForEach(store.servers) { s in Text(s.name).tag(s.id) } }
      TextField("仓库", text: $repo)
      TextField("用户名", text: $username)
      TextField("远端 SSH 私钥路径", text: $ssh)
      SecureField("HTTPS 令牌", text: $token)
      Button("添加只读授权") {
        Task {
          do {
            let fields: Args = [
              "repository": .string(repo), "serverId": .string(sid), "username": .string(username),
              "sshKeyPath": ssh.isEmpty ? .null : .string(ssh), "token": .string(token),
              "allowPush": false,
            ]
            try await store.runtime.call("git_grant_save", ["draft": .object(fields)])
            token = ""
            await reload()
          } catch { feedback = error.localizedDescription }
        }
      }.disabled(sid.isEmpty || repo.isEmpty)
      Text(feedback)
      ForEach(grants.indices, id: \.self) { i in
        let g = grants[i]
        HStack {
          Text(g["repository"].text)
          Spacer()
          Button("测试") { act("test", g) }
          Button("撤销", role: .destructive) { act("delete", g) }
        }
      }
    }.formStyle(.grouped).task {
      sid = store.server?.id ?? store.servers.first?.id ?? ""
      await reload()
    }
  }
  func act(_ action: String, _ g: JSON) {
    Task {
      do {
        try await store.runtime.call("git_grant_" + action, ["id": g["id"]])
        await reload()
        feedback = "已完成"
      } catch { feedback = error.localizedDescription }
    }
  }
  func reload() async {
    do {
      grants = try await store.runtime.call("git_grant_list").list
      feedback = ""
    } catch { feedback = error.localizedDescription }
  }
}
struct Permissions: View {
  @Bindable var store: Workspace
  var section: Int? = nil
  @State private var newPath = ""
  @AppStorage("skipWriteBackup") var skipWrite = false
  @AppStorage("skipDeleteBackup") var skipDelete = false
  @AppStorage("retention") var retention = 30
  @AppStorage("protected") var paths = ""
  @State var message = ""
  var body: some View {
    Form {
      if section == nil || section == 0 {
        Section {
          Text("只读禁止写入。按需确认逐项询问。完全访问直接执行日常写入，严重操作仍按策略审批。受保护路径和第三方工具另按安全设置处理。")
          mode("新任务默认值", $store.defaultMode)
          if let id = store.server?.id {
            mode(
              "当前服务器默认",
              Binding(
                get: { store.serverModes[id] ?? store.defaultMode },
                set: { store.serverModes[id] = $0 }))
            Button("跟随全局") { store.serverModes[id] = nil }.disabled(store.serverModes[id] == nil)
          }
          mode("当前任务覆盖", $store.permission).disabled(
            store.chat == nil || store.chat?.database != nil)
          Button("跟随默认") { store.edit(store.selected) { $0.permissionMode = nil } }.disabled(
            store.chat?.permissionMode == nil)
        }
        Section {
          Toggle("允许提权", isOn: $store.allowSudo)
          Text("只读模式始终禁用提权。").foregroundStyle(.secondary)
        }
        Section("受保护路径") {
          HStack {
            TextField("输入绝对路径，例如 /etc/nginx 或 /srv/prod", text: $newPath)
            Button("添加") {
              var path = newPath.trimmingCharacters(in: .whitespacesAndNewlines)
              guard path.hasPrefix("/"), !path.contains("\n"), !path.contains("\r") else {
                message = "请输入以 / 开头的绝对路径"
                return
              }
              while path.count > 1 && path.last == "/" { path.removeLast() }
              if !paths.components(separatedBy: "\n").contains(path) {
                paths = ([paths, path].filter { !$0.isEmpty }).joined(separator: "\n")
              }
              newPath = ""
              message = ""
            }
          }
          ForEach(paths.split(separator: "\n").map(String.init), id: \.self) { path in
            HStack {
              Text(path).textSelection(.enabled)
              Spacer()
              Button("移除", role: .destructive) {
                paths = paths.components(separatedBy: "\n").filter { $0 != path }.joined(
                  separator: "\n")
              }
            }
          }
        }
      }
      if section == 1 {
        Section("外部工具") {
          Text("当前已启用 \(store.enabledTools.count) 个工具")
          ForEach(store.enabledTools.sorted(), id: \.self) { tool in
            HStack {
              Text(tool)
              Spacer()
              Button("停用") { store.enabledTools.remove(tool) }
            }
          }
          Button("管理 MCP") {
            store.navigate(.mcp)
            store.section = 1
          }
        }
      }
      if section == 3 {
        Section("应用范围") {
          LabeledContent("新任务默认值", value: label(store.defaultMode))
          ForEach(store.servers.filter { store.serverModes[$0.id] != nil }) { server in
            HStack {
              Text(server.name)
              Spacer()
              Text(label(store.serverModes[server.id] ?? ""))
              Button("跟随全局") { store.serverModes[server.id] = nil }
            }
          }
          ForEach(store.chats.filter { $0.permissionMode != nil }) { row in
            HStack {
              Text(row.title)
              Spacer()
              Text(label(store.effectiveMode(row)))
              Button("跟随默认") { store.edit(row.id) { $0.permissionMode = nil } }
            }
          }
        }
      }
      if section == nil || section == 2 {
        Section("服务器文件备份") {
          Toggle("写入前备份", isOn: Binding(get: { !skipWrite }, set: { skipWrite = !$0 }))
          Toggle("删除前备份", isOn: Binding(get: { !skipDelete }, set: { skipDelete = !$0 }))
          Stepper("保留 \(retention) 天", value: $retention, in: 1...365)
        }
        Section("本机配置") {
          Button("导出配置…") {
            let p = NSSavePanel()
            p.nameFieldStringValue = "BLS-Work.json"
            guard p.runModal() == .OK, let url = p.url else { return }
            Task {
              do {
                try await store.runtime.call("backup_export", ["path": .string(url.path)])
                message = "已导出配置"
              } catch { message = error.localizedDescription }
            }
          }
        }
      }
      if !message.isEmpty { Text(message).textSelection(.enabled) }
    }.formStyle(.grouped)
  }
  func label(_ mode: String) -> String {
    ["readonly": "只读", "ask": "按需确认", "full": "完全访问"][mode] ?? "按需确认"
  }
  func mode(_ title: String, _ value: Binding<String>) -> some View {
    VStack(alignment: .leading, spacing: 8) {
      HStack {
        Text(title).font(.headline)
        Spacer()
        Picker(title, selection: value) {
          ForEach(["readonly", "ask", "full"], id: \.self) { m in Text(label(m)).tag(m) }
        }.pickerStyle(.menu).labelsHidden().fixedSize()
      }
      Text(
        value.wrappedValue == "full"
          ? "普通写入将直接执行，严重操作仍按策略审批。"
          : value.wrappedValue == "ask" ? "写入、修改和删除需要确认。" : "只执行查询，写入、修改和删除会被拒绝。"
      ).foregroundStyle(.secondary)
    }.padding(.vertical, 6)
  }
}

/// A provider may accept model IDs that are not in its published catalog.
/// Never select the first suggestion just because the catalog changed.
struct ModelIDField: NSViewRepresentable {
  @Binding var value: String
  let options: [String]

  func makeCoordinator() -> Coordinator { Coordinator(self) }
  func makeNSView(context: Context) -> NSComboBox {
    let field = NSComboBox()
    field.setAccessibilityLabel("模型 ID")
    field.placeholderString = "输入或选择模型 ID"
    field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    field.setContentHuggingPriority(.defaultLow, for: .horizontal)
    field.delegate = context.coordinator
    return field
  }
  func updateNSView(_ field: NSComboBox, context: Context) {
    let coordinator = context.coordinator
    coordinator.owner = self
    field.isEnabled = context.environment.isEnabled
    guard (field.currentEditor() as? NSTextView)?.hasMarkedText() != true else { return }
    coordinator.refreshing = true
    defer { coordinator.refreshing = false }
    if coordinator.items != options {
      coordinator.items = options
      field.removeAllItems()
      field.addItems(withObjectValues: options)
    }
    if field.stringValue != value { field.stringValue = value }
    if field.currentEditor() == nil {
      if let row = options.firstIndex(of: value) {
        if row != field.indexOfSelectedItem { field.selectItem(at: row) }
      } else if field.indexOfSelectedItem >= 0 {
        field.deselectItem(at: field.indexOfSelectedItem)
        field.stringValue = value
      }
    }
  }
  @MainActor final class Coordinator: NSObject, NSComboBoxDelegate {
    var owner: ModelIDField
    var refreshing = false
    var items = [String]()
    init(_ owner: ModelIDField) { self.owner = owner }
    func controlTextDidChange(_ note: Notification) {
      guard !refreshing, let field = note.object as? NSComboBox, field.isEnabled,
        (field.currentEditor() as? NSTextView)?.hasMarkedText() != true
      else { return }
      owner.value = field.stringValue
    }
    func comboBoxSelectionDidChange(_ note: Notification) {
      guard !refreshing, let field = note.object as? NSComboBox, field.isEnabled,
        let id = field.objectValueOfSelectedItem as? String, owner.options.contains(id)
      else { return }
      owner.value = id
    }
  }
}
