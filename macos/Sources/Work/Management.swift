import SwiftUI

private enum McpSheet: Identifiable {
  case editor(McpDraft)
  case detail(McpListing)
  case importing, activity
  var id: String {
    switch self {
    case .editor(let draft): draft.id.uuidString
    case .detail(let item): item.id
    case .importing: "import"
    case .activity: "activity"
    }
  }
}

struct Connections: View {
  let store: Workspace
  var sectionOverride: Int? = nil
  var switchSection: (() -> Void)? = nil
  @State private var sheet: McpSheet?
  @State private var pendingDelete: McpServer?
  private var market: Bool { (sectionOverride ?? store.section) == 0 }
  private var directory: McpDirectory { store.mcpDirectory }
  private func changeSection() {
    if let switchSection { switchSection() } else { store.section = market ? 1 : 0 }
  }
  private func edit(_ server: McpServer) { sheet = .editor(McpDraft(server)) }

  var body: some View {
    VStack(spacing: 0) {
      if !market || !directory.history.isEmpty {
        HStack(spacing: 12) {
          if !market {
            Text("\(store.mcp.count) 个实例").foregroundStyle(.secondary)
          }
          Spacer()
          if !directory.history.isEmpty {
            Button("下载记录 · \(directory.history.count)", systemImage: "arrow.down.circle") {
              sheet = .activity
            }
          }
          if !market {
            Button("导入 JSON", systemImage: "square.and.arrow.down") { sheet = .importing }
            Button("自定义添加", systemImage: "plus") { sheet = .editor(McpDraft()) }
              .accessibilityIdentifier("mcp.custom")
          }
        }.padding(.horizontal, 22).padding(.top, 14)
      }
      if !directory.operationError.isEmpty {
        HStack {
          Text(directory.operationError).textSelection(.enabled).foregroundStyle(.orange)
          Spacer()
          Button("关闭", systemImage: "xmark") { directory.operationError = "" }.labelStyle(.iconOnly)
        }.padding()
      }
      if market {
        McpMarket(
          store: store, directory: directory, detail: { sheet = .detail($0) }, edit: edit,
          add: { sheet = .editor(McpDraft($0)) }, manage: changeSection)
      } else if store.mcpError != nil {
        McpReadFailure(store: store).padding()
        Spacer()
      } else if store.mcp.isEmpty {
        ContentUnavailableView {
          Label("还没有 MCP 连接", systemImage: "cable.connector")
        } description: {
          Text("从市场添加，或自定义远程 / 本地服务。")
        } actions: {
          Button("前往市场", action: changeSection)
          Button("自定义添加", systemImage: "plus") { sheet = .editor(McpDraft()) }
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
      } else {
        Form {
          Section("本地连接") {
            ForEach(store.mcp) { server in
              McpInstance(
                store: store, server: server, edit: { edit(server) },
                remove: { pendingDelete = server })
            }
          }
          Text("配置与能力缓存保存在本机。环境变量和请求头的值存入系统钥匙串。").foregroundStyle(.secondary)
        }.formStyle(.grouped)
      }
    }
    .task { await store.reloadMcp() }
    .sheet(item: $sheet) { page in
      switch page {
      case .editor(let draft):
        McpEditor(store: store, draft: draft)
      case .importing:
        McpImport(store: store)
      case .detail(let item):
        McpDetail(store: store, item: item, edit: edit, add: { sheet = .editor(McpDraft($0)) })
      case .activity:
        McpActivity(store: store, edit: edit)
      }
    }
    .alert(
      "删除 MCP 连接",
      isPresented: Binding(get: { pendingDelete != nil }, set: { if !$0 { pendingDelete = nil } }),
      presenting: pendingDelete
    ) { item in
      Button("取消", role: .cancel) {}
      Button("删除", role: .destructive) {
        Task {
          do { try await directory.remove(store, server: item) } catch {
            directory.operationError = error.localizedDescription
          }
        }
      }
    } message: {
      Text("删除「" + $0.name + "」？它的工具会从后续任务中移除。")
    }
  }
}

private struct McpMarket: View {
  let store: Workspace
  @Bindable var directory: McpDirectory
  let detail: (McpListing) -> Void
  let edit: (McpServer) -> Void
  let add: (McpListing) -> Void
  let manage: () -> Void

  private func search(_ more: Bool = false) {
    Task { await directory.search(store.runtime, more: more) }
  }
  var body: some View {
    Form {
      Section("本地运行环境") {
        HStack(spacing: 14) {
          ForEach(["uvx", "npx", "docker"], id: \.self) { tool in
            HStack(spacing: 5) {
              Text(tool == "docker" ? "Docker" : tool)
              Text(directory.state(tool)).foregroundStyle(.secondary)
            }
          }
          Spacer()
          if directory.checking { ProgressView().controlSize(.small) }
          Button("重新检测", systemImage: "arrow.clockwise") {
            Task { await directory.detect(store.runtime) }
          }.disabled(directory.checking)
        }
        if !directory.runtimeError.isEmpty {
          Text(directory.runtimeError).foregroundStyle(.orange).textSelection(.enabled)
        } else if directory.statuses == .null {
          Text("尚未检测本机运行环境。搜索或点「重新检测」后会显示最新状态。").foregroundStyle(.secondary)
        }
        if !directory.details.isEmpty {
          DisclosureGroup("诊断详情") {
            ForEach(directory.details.indices, id: \.self) { index in
              let row = directory.details[index]
              Text(
                ["label", "version", "message", "path", "detail"].map { row[$0].text }.filter {
                  !$0.isEmpty
                }.joined(separator: " · ")
              )
              .font(.callout).textSelection(.enabled)
            }
          }
        }
      }
      Section("官方 MCP Registry") {
        HStack {
          WorkSearchField("关键词，例如 postgres、github", text: $directory.query, submit: { search() })
          if directory.loading { ProgressView().controlSize(.small) }
          Button(directory.loading && directory.cursor.isEmpty ? "搜索中…" : "搜索") { search() }
            .disabled(directory.loading || directory.short)
        }
        McpReadFailure(store: store)
        if directory.short {
          Text("请输入至少 3 个字符，或留空浏览全部服务。").foregroundStyle(.secondary)
        } else if !directory.error.isEmpty {
          HStack {
            Text(directory.error).foregroundStyle(.orange)
            Spacer()
            Button("重试") { search(!directory.cursor.isEmpty) }
          }
        } else if directory.searched && !directory.loading && directory.listings.isEmpty {
          Text(directory.cursor.isEmpty ? "没有找到匹配的 MCP 服务，请尝试其他关键词。" : "本页没有适配当前客户端的 MCP 服务。")
            .foregroundStyle(.secondary)
        }
        ForEach(directory.listings) { item in listing(item) }
        if !directory.cursor.isEmpty && directory.error.isEmpty {
          Button(directory.loading ? "加载中…" : "加载更多") { search(true) }.disabled(directory.loading)
        }
      }
      McpSkills(store: store)
    }.formStyle(.grouped)
  }
  private func listing(_ item: McpListing) -> some View {
    let server = store.mcp.first(where: item.matches)
    let blocked = item.local && (directory.checking || directory.blocked(item.launch.command))
    let busy = server.map { directory.pending.contains($0.id) } ?? false
    return HStack(alignment: .top, spacing: 12) {
      Image(systemName: item.local ? "terminal" : "globe").font(.title2).foregroundStyle(.secondary)
        .frame(width: 28, height: 28)
      VStack(alignment: .leading, spacing: 6) {
        Text(item.name).font(.headline).textSelection(.enabled)
        Text(
          [
            item.entry["publisher"].text, item.entry["version"].text,
            server?.connectionState ?? (item.local ? "需要本地运行环境" : "可添加"),
          ].filter { !$0.isEmpty }.joined(separator: " · ")
        )
        .font(.callout).foregroundStyle(.secondary)
        Text(item.entry["description"].text).foregroundStyle(.secondary).lineLimit(3).textSelection(
          .enabled)
        if item.local {
          Text(item.launch.command + " · " + directory.state(item.launch.command))
          Text(item.target).font(.callout.monospaced()).textSelection(.enabled)
          if blocked {
            McpRuntimeHelp(command: item.launch.command)
          }
        }
        if busy {
          ProgressView(item.local ? "正在连接本地服务，首次运行可能需要下载依赖或镜像。" : "正在连接服务…")
            .progressViewStyle(.linear).controlSize(.small)
        } else if let error = server?.error, !error.isEmpty {
          McpFailure(message: error)
        }
        HStack {
          Button("查看详情") { detail(item) }
          if let server {
            if server.needsAuthorization && server.enabled {
              Button("配置授权") { edit(server) }
            } else if server.enabled && ["error", "tools_error"].contains(server.status) {
              Button("重试") { directory.connect(store, server: server) }.disabled(blocked || busy)
            } else {
              Button("管理", action: manage)
            }
          } else {
            Button(item.local ? "下载并连接" : "连接") {
              if item.local { detail(item) } else { add(item) }
            }.disabled(blocked || directory.saving || store.mcpError != nil)
          }
        }
      }.frame(maxWidth: .infinity, alignment: .leading)
    }.padding(.vertical, 6)
  }
}

private struct McpFailure: View {
  let message: String
  var body: some View {
    DisclosureGroup("错误详情") {
      Text(message).font(.callout.monospaced()).textSelection(.enabled).fixedSize(
        horizontal: false, vertical: true)
    }.foregroundStyle(.orange)
  }
}

private struct McpRuntimeHelp: View {
  let command: String
  var body: some View {
    let url = [
      "npx": "https://nodejs.org/en/download",
      "uvx": "https://docs.astral.sh/uv/getting-started/installation/",
      "docker": "https://docs.docker.com/desktop/setup/install/mac-install/",
    ][command]
    if let url, let destination = URL(string: url) { Link("查看运行环境安装说明", destination: destination) }
  }
}

private struct McpDetail: View {
  let store: Workspace
  let item: McpListing
  let edit: (McpServer) -> Void
  let add: (McpListing) -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var issue = ""
  var body: some View {
    let directory = store.mcpDirectory
    let current = directory.listings.first(where: { $0.id == item.id }) ?? item
    let instances = store.mcp.filter(current.matches)
    VStack(alignment: .leading, spacing: 14) {
      Text(current.name).font(.title2.bold()).textSelection(.enabled)
      ScrollView {
        VStack(alignment: .leading, spacing: 12) {
          Text(current.entry["description"].text).textSelection(.enabled)
          Text(
            ["publisher", "version"].map { current.entry[$0].text }.filter { !$0.isEmpty }.joined(
              separator: " · ")
          ).foregroundStyle(.secondary)
          if let url = current.source {
            Link("官方文档", destination: url)
            Text(url.absoluteString).textSelection(.enabled)
          }
          Divider()
          Text(current.local ? "本地进程（stdio）" : "Streamable HTTP").font(.headline)
          Text(current.target).font(.body.monospaced()).textSelection(.enabled)
          if current.local {
            Text("首次连接会在本机下载并运行此服务，请确认来源可信。").foregroundStyle(.secondary)
            HStack {
              Text(directory.state(current.launch.command))
              Button("重新检测运行环境") { Task { await directory.detect(store.runtime) } }.disabled(
                directory.checking)
            }
            if directory.blocked(current.launch.command) {
              McpRuntimeHelp(command: current.launch.command)
            }
            if !directory.runtimeError.isEmpty {
              Text(directory.runtimeError).foregroundStyle(.orange)
            }
          }
          if !instances.isEmpty {
            Text("已配置的实例").font(.headline)
            ForEach(instances) { server in
              HStack {
                Text(server.name)
                Spacer()
                Button("配置") { edit(server) }.disabled(directory.pending.contains(server.id))
              }
            }
          }
          if !issue.isEmpty { Text(issue).foregroundStyle(.orange) }
        }.frame(maxWidth: .infinity, alignment: .leading)
      }
      HStack {
        Spacer()
        Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
        Button(current.local ? "下载并连接" : "添加连接") {
          if !current.local {
            add(current)
            return
          }
          Task {
            do {
              try await directory.save(store, draft: McpDraft(current))
              dismiss()
            } catch { issue = error.localizedDescription }
          }
        }.disabled(
          directory.saving || store.mcpError != nil
            || (current.local
              && (!instances.isEmpty || directory.checking
                || directory.blocked(current.launch.command)))
        )
      }
    }.padding(22).frame(width: 516, height: 412)
  }
}

private struct McpInstance: View {
  let store: Workspace
  let server: McpServer
  let edit: () -> Void
  let remove: () -> Void
  private var directory: McpDirectory { store.mcpDirectory }
  private var pending: Bool { directory.pending.contains(server.id) }
  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack(alignment: .firstTextBaseline) {
        Image(systemName: server.transport == "http" ? "globe" : "terminal").foregroundStyle(
          .secondary)
        Text(server.name).font(.headline).textSelection(.enabled)
        Text(pending ? "测试中…" : server.connectionState).foregroundStyle(.secondary)
        Spacer()
        if pending { ProgressView().controlSize(.small) }
        Toggle(
          "启用服务",
          isOn: Binding(
            get: { server.enabled },
            set: { value in
              var draft = McpDraft(server)
              draft.enabled = value
              store.perform { try await directory.save(store, draft: draft, refresh: false) }
            })
        ).labelsHidden().toggleStyle(.switch)
      }
      Text(
        [
          server.transport == "http" ? server.url ?? "" : server.command ?? "", server.scopeLabel,
          server.defaultEnabled ? "默认勾选" : "", server.protocolVersion ?? "",
        ].filter { !$0.isEmpty }.joined(separator: " · ")
      )
      .font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
      HStack {
        if server.needsAuthorization { Button("配置授权", action: edit) }
        Button("测试 / 刷新") { directory.connect(store, server: server) }.disabled(!server.enabled)
        Button("编辑", action: edit)
        Button("删除", role: .destructive, action: remove)
      }
      if pending {
        ProgressView().progressViewStyle(.linear).controlSize(.small)
      } else if let error = server.error, !error.isEmpty {
        McpFailure(message: error)
        if let command = server.command, ["npx", "uvx", "docker"].contains(command) {
          HStack {
            McpRuntimeHelp(command: command)
            Button("重新检测并重试") {
              Task {
                await directory.detect(store.runtime)
                if !directory.blocked(command), directory.runtimeError.isEmpty {
                  directory.connect(store, server: server)
                } else {
                  directory.operationError =
                    directory.runtimeError.isEmpty
                    ? command + " · " + directory.state(command) : directory.runtimeError
                }
              }
            }.disabled(!server.enabled || directory.checking)
          }
        }
      }
      ForEach(server.warnings ?? [], id: \.self) {
        Text($0).foregroundStyle(.orange).textSelection(.enabled)
      }
      if server.status == "connected" && server.capabilities.isEmpty {
        Text("已连接，但这个服务没有声明可用的工具、资源或提示模板。").foregroundStyle(.secondary)
      }
      if !server.capabilities.isEmpty {
        DisclosureGroup {
          McpCapabilityPreview(store: store, server: server)
            .id([server.id, server.status, store.selected, server.url ?? "", server.command ?? ""])
          capabilities
        } label: {
          Text(server.enabled && server.status == "connected" ? "可用能力" : "上次发现的工具")
          Text(
            "\(server.tools?.count ?? 0) 个工具 · \(server.resources?.count ?? 0) 个资源 · \(server.prompts?.count ?? 0) 个提示"
          )
          .font(.callout).foregroundStyle(.secondary)
        }
      }
      if store.chat?.database == nil && store.chat != nil {
        DisclosureGroup("当前会话的工具选择") { McpConversationChoices(store: store, server: server) }
      }
    }.disabled(pending || directory.saving).padding(.vertical, 6)
  }
  @ViewBuilder private var capabilities: some View {
    ForEach(Array((server.tools ?? []).enumerated()), id: \.offset) { _, tool in
      Toggle(
        isOn: Binding(
          get: { tool["enabled"].flag },
          set: { value in
            guard directory.pending.insert(server.id).inserted else { return }
            store.perform {
              defer { directory.pending.remove(server.id) }
              try await store.runtime.call(
                "mcp_tool_set_enabled",
                [
                  "id": .string(server.id), "tool": tool["name"], "enabled": .bool(value),
                ])
              await store.reloadMcp()
            }
          })
      ) {
        VStack(alignment: .leading) {
          Text(tool["name"].text + (tool["readOnly"].flag ? " · 只读" : ""))
          Text(tool["description"].text).font(.callout).foregroundStyle(.secondary)
        }
      }.help("设置全部会话能否使用此工具")
    }
    ForEach(Array((server.resources ?? []).enumerated()), id: \.offset) { _, item in
      Text("资源 · " + item["uri"].text).textSelection(.enabled)
    }
    ForEach(Array((server.prompts ?? []).enumerated()), id: \.offset) { _, item in
      Text("提示模板 · " + item["name"].text).textSelection(.enabled)
    }
  }
}

private struct McpActivity: View {
  let store: Workspace
  let edit: (McpServer) -> Void
  @Environment(\.dismiss) private var dismiss
  var body: some View {
    let directory = store.mcpDirectory
    VStack(alignment: .leading) {
      Text("下载与连接记录").font(.title2.bold())
      List(directory.history, id: \.self) { id in
        if let server = store.mcp.first(where: { $0.id == id }) {
          VStack(alignment: .leading) {
            HStack {
              Text(server.name).font(.headline)
              Spacer()
              if directory.pending.contains(id) {
                ProgressView().controlSize(.small)
                Text("正在连接服务…")
              } else {
                Text(server.connectionState)
                if server.needsAuthorization {
                  Button("配置授权") { edit(server) }
                } else if server.status != "connected" && server.enabled {
                  Button("重试") { directory.connect(store, server: server) }
                }
              }
            }
            if let message = server.error, !message.isEmpty { McpFailure(message: message) }
          }.padding(.vertical, 6)
        }
      }
      HStack {
        Button("清除已完成记录") { directory.history.removeAll { !directory.pending.contains($0) } }
        Spacer()
        Button("完成") { dismiss() }.keyboardShortcut(.cancelAction)
      }
    }.padding(22).frame(width: 540, height: 376)
  }
}

struct McpEditor: View {
  let store: Workspace
  @State var draft: McpDraft
  @State private var testing = false
  @State private var status = ""
  @State private var success = false
  @Environment(\.dismiss) private var dismiss
  private var title: String {
    if draft.existing != nil { return "编辑 MCP 连接" }
    if let catalog = draft.catalog { return "添加 " + catalog.name }
    return "自定义 MCP 连接"
  }
  private var busy: Bool { testing || store.mcpDirectory.saving }
  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      Text(title).font(.title2.bold()).padding([.horizontal, .top], 20)
      Form {
        Section {
          WorkFormField("名称", text: $draft.name)
          if draft.catalog == nil {
            Picker("传输", selection: $draft.transport) {
              Text("远程 HTTP").tag("http")
              Text("本地进程（stdio）").tag("stdio")
            }
          }
          if draft.http {
            WorkFormField("服务地址", text: $draft.url, prompt: "https://…/mcp", width: 334)
            if draft.catalog != nil {
              WorkFormSecureField("访问令牌（如服务要求）", text: $draft.token, prompt: "Bearer 令牌，可选")
            } else {
              McpSecretRows(title: "请求 Header", fields: $draft.headers)
            }
          } else {
            WorkFormField("启动命令", text: $draft.command, prompt: "npx、uvx 或本机可执行文件")
            WorkFormTextArea(
              "参数，每行一个",
              text: Binding(
                get: { draft.arguments.joined(separator: "\n") },
                set: { draft.arguments = $0.components(separatedBy: "\n") }), lines: 2...4)
            McpSecretRows(title: "环境变量", fields: $draft.env)
            Text("测试或添加连接会在本机运行上述命令，首次运行可能下载依赖或镜像。请核对来源。")
              .font(.callout).foregroundStyle(.secondary)
          }
        }
        Section {
          Picker("作用范围", selection: scope) {
            Text("全局").tag("global")
            if scope.wrappedValue == "preserve" { Text("保留原绑定").tag("preserve") }
            if let row = store.chat, row.database == nil {
              Text("仅限服务器 · " + store.displayServer).tag("onlyServer")
              Text("仅限对话 · " + row.title).tag("onlyWorkspace")
            }
          }
          Toggle("启用这个连接", isOn: $draft.enabled)
          Toggle("连接成功后默认勾选", isOn: $draft.defaultEnabled)
        }
      }.formStyle(.grouped).disabled(busy)
      if !status.isEmpty {
        ScrollView {
          Text(status).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxHeight: 66).padding(.horizontal, 20).foregroundStyle(
          success ? Color.green : Color.orange)
      }
      HStack {
        Button("取消") { dismiss() }.keyboardShortcut(.cancelAction).disabled(busy)
        Spacer()
        if busy { ProgressView().controlSize(.small) }
        Button("测试并发现工具") { run(save: false) }.disabled(!draft.valid || busy)
        Button(draft.existing == nil ? "添加连接" : "保存") { run(save: true) }
          .buttonStyle(.borderedProminent).disabled(!draft.valid || busy)
      }.padding(18)
    }.frame(width: 570, height: draft.http ? (draft.catalog == nil ? 475 : 408) : 580)
      .interactiveDismissDisabled(busy)
      .onChange(of: try? draft.request()) { _, _ in status = "" }
  }
  private var scope: Binding<String> {
    Binding(
      get: {
        let current = draft.binding["scope"].text
        if current == "global" { return current }
        guard let row = store.chat, row.database == nil,
          draft.binding["serverId"].text == row.serverId,
          current == "onlyServer"
            || (current == "onlyWorkspace" && draft.binding["workspaceId"].text == row.id)
        else { return "preserve" }
        return current
      },
      set: { value in
        var next: Args = ["scope": .string(value)]
        if value != "global", let row = store.chat {
          next["serverId"] = .string(row.serverId)
          if value == "onlyWorkspace" { next["workspaceId"] = .string(row.id) }
        }
        draft.binding = .object(next)
      })
  }
  private func run(save: Bool) {
    status = ""
    success = false
    var input = draft
    if input.arguments != input.existing?.args { input.arguments.removeAll { $0.isEmpty } }
    testing = true
    Task {
      defer { testing = false }
      do {
        if save {
          try await store.mcpDirectory.save(store, draft: input)
          dismiss()
        } else {
          let result = try await store.runtime.call(
            "mcp_server_test_draft", ["request": try input.request()])
          success = result["ok"].flag
          status =
            success
            ? "连接成功 · 已发现 \(result["tools"].list.count) 个工具"
            : (result["error"].text.isEmpty ? "连接未完成" : result["error"].text)
        }
      } catch { status = error.localizedDescription }
    }
  }
}

private struct McpSecretRows: View {
  let title: String
  @Binding var fields: [McpSecretField]
  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      HStack {
        Text(title)
        Spacer()
        Button("添加", systemImage: "plus") { fields.append(McpSecretField()) }
      }
      ForEach($fields) { $field in
        HStack {
          TextField("名称", text: $field.name).disabled(field.saved)
          SecureField(field.saved ? "已保存，留空保留原值" : "值", text: $field.value)
          Button("移除", systemImage: "minus.circle") {
            let id = field.id
            fields.removeAll { $0.id == id }
          }.labelStyle(.iconOnly)
        }.textFieldStyle(.roundedBorder)
      }
    }
  }
}

struct McpImport: View {
  let store: Workspace
  @Environment(\.dismiss) private var dismiss
  @State private var text = ""
  @State private var drafts = [McpDraft]()
  @State private var message = ""
  @State private var saving = false
  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text("导入 MCP JSON").font(.title2.bold())
      if drafts.isEmpty {
        Text("粘贴 mcpServers / servers 配置，先预览再确认。")
        TextEditor(text: $text).font(.body.monospaced()).overlay(
          RoundedRectangle(cornerRadius: 6).stroke(.separator))
      } else {
        Text("确认后会保存并连接以下服务。本地命令可能下载并运行程序，请逐项核对来源。")
        List(drafts) { draft in
          VStack(alignment: .leading, spacing: 5) {
            Text(draft.name).font(.headline)
            Text(draft.target).font(.callout.monospaced()).textSelection(.enabled).fixedSize(
              horizontal: false, vertical: true)
            let fields = draft.http ? draft.headers : draft.env
            if !fields.isEmpty {
              Text(fields.map(\.name).joined(separator: ", ")).foregroundStyle(.secondary)
            }
          }.padding(.vertical, 4)
        }
      }
      if !message.isEmpty { Text(message).foregroundStyle(.orange).textSelection(.enabled) }
      HStack {
        Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
        Spacer()
        if saving { ProgressView().controlSize(.small) }
        if drafts.isEmpty {
          Button("解析预览") {
            do {
              drafts = try McpDraft.parseImport(text)
              message = ""
              text = ""
            } catch { message = error.localizedDescription }
          }.disabled(text.isEmpty)
        } else {
          Button("确认添加 \(drafts.count) 个") {
            saving = true
            Task {
              defer { saving = false }
              do {
                while let first = drafts.first {
                  try await store.mcpDirectory.save(store, draft: first)
                  drafts.removeFirst()
                }
                dismiss()
              } catch { message = error.localizedDescription }
            }
          }.buttonStyle(.borderedProminent)
        }
      }.disabled(saving)
    }.padding(22).frame(width: 540, height: 410).interactiveDismissDisabled(saving)
  }
}

private struct McpCapabilityPreview: View {
  let store: Workspace
  let server: McpServer
  @State private var query = ""
  @State private var group = ""
  @State private var chosen = ""
  @State private var input = "{}"
  @State private var output = ""
  @State private var running = false
  @State private var recent = [String]()
  struct Item: Identifiable {
    let method: String
    let data: JSON
    var target: String { data[method == "resources/read" ? "uri" : "name"].text }
    var id: String { method + ":" + target }
    var filter: String {
      method != "tools/call" ? method : (data["readOnly"].flag ? "read" : "write")
    }
    var allowed: Bool { method != "tools/call" || (data["enabled"].flag && data["readOnly"].flag) }
  }
  var entries: [Item] {
    var items = (server.tools ?? []).map { Item(method: "tools/call", data: $0) }
    items += (server.resources ?? []).map { Item(method: "resources/read", data: $0) }
    items += (server.prompts ?? []).map { Item(method: "prompts/get", data: $0) }
    return items.filter { entry in
      (group.isEmpty || group == entry.filter)
        && (query.isEmpty
          || (entry.target + " " + entry.data["description"].text).localizedCaseInsensitiveContains(
            query))
    }
  }
  var available: Bool {
    server.enabled && server.status == "connected"
      && (server.scope == "global" || store.chat.map(server.matches) == true)
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      HStack {
        WorkSearchField("搜索工具、资源或提示模板", text: $query)
        Picker("类型", selection: $group) {
          Text("全部").tag("")
          Text("只读工具").tag("read")
          Text("其他工具").tag("write")
          Text("资源").tag("resources/read")
          Text("提示模板").tag("prompts/get")
        }.labelsHidden().fixedSize()
      }
      if entries.isEmpty {
        Text("没有匹配的能力").foregroundStyle(.secondary)
      } else {
        Picker("预览", selection: $chosen) {
          Text("选择能力").tag("")
          ForEach(entries) { Text($0.target).tag($0.id) }
        }
      }
      if let entry = entries.first(where: { $0.id == chosen }) {
        Text(entry.data["description"].text).textSelection(.enabled)
        if entry.method != "resources/read" {
          let schema = entry.data[entry.method == "tools/call" ? "inputSchema" : "arguments"]
          if schema != .null {
            DisclosureGroup("参数定义") {
              Text(schema.serialized).font(.callout.monospaced()).textSelection(.enabled)
            }
          }
          WorkFormTextArea("参数 JSON", text: $input)
        }
        if !entry.allowed { Text("只允许预览已启用的只读工具。变更操作请在对话中按权限执行。").foregroundStyle(.secondary) }
        Button("运行预览") { run(entry) }.disabled(!available || !entry.allowed || running)
        if running { ProgressView().controlSize(.small) }
        if !output.isEmpty {
          ScrollView {
            Text(output).font(.callout.monospaced()).textSelection(.enabled).frame(
              maxWidth: .infinity, alignment: .leading)
          }.frame(maxHeight: 180)
        }
      }
      if !recent.isEmpty {
        DisclosureGroup("本次预览记录") { Text(recent.joined(separator: "\n")).textSelection(.enabled) }
      }
    }.disabled(running)
      .onChange(of: group) { _, _ in chosen = "" }
      .onChange(of: query) { _, _ in chosen = "" }
      .onChange(of: chosen) { _, _ in
        input = "{}"
        output = ""
      }
      .onChange(of: input) { _, _ in output = "" }
  }
  private func run(_ entry: Item) {
    guard entry.allowed, available, !running else { return }
    guard let arguments = try? JSONDecoder().decode(JSON.self, from: Data(input.utf8)),
      case .object = arguments
    else {
      output = "请输入有效的 JSON 对象。"
      return
    }
    let args: Args = [
      "id": .string(server.id), "method": .string(entry.method), "target": .string(entry.target),
      "arguments": arguments, "serverId": store.chat.map { .string($0.serverId) } ?? .null,
      "workspaceId": store.chat.map { .string($0.id) } ?? .null,
    ]
    running = true
    output = ""
    Task {
      let start = Date()
      var ok = false
      defer {
        running = false
        recent.insert(
          entry.target + (ok ? " · 成功" : " · 失败")
            + " · \(Int(-start.timeIntervalSinceNow * 1000)) ms", at: 0)
        recent = Array(recent.prefix(20))
      }
      do {
        let reply = try await store.runtime.call("mcp_preview", args)
        ok = !reply["isError"].flag
        let text = reply.serialized
        output = String(text.prefix(32000)) + (text.count > 32000 ? "\n预览已截断" : "")
      } catch { output = error.localizedDescription }
    }
  }
}
