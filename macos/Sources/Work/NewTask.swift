import SwiftUI

struct NewChat: View {
  @Bindable var store: Workspace
  @State var serverID = ""
  @State var query = ""
  @State var entry = ServerEntry()
  @State var issue = ""
  @State private var tested = false
  @State var saving = false
  @State var addingDatabase = false
  @State var addingServer = false
  @State var databases = false
  @State private var searching = false
  @State var databaseID = ""
  var profile: JSON? { store.databaseList.first { $0["id"].text == databaseID } }
  var server: Server? { store.servers.first { $0.id == serverID } }
  var canStart: Bool {
    profile != nil || server != nil
      || (addingServer && entry.valid)
  }
  var body: some View {
    HStack(spacing: 0) {
      VStack(alignment: .leading, spacing: 12) {
        Picker("连接类型", selection: $databases) {
          Text("服务器").tag(false)
          Text("数据库").tag(true)
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .onChange(of: databases) { _, _ in
          query = ""
          issue = ""
          databaseID = ""
          serverID = ""
          addingServer = false
          searching = true
        }
        WorkSearchField(
          databases ? "搜索数据库" : "搜索服务器", text: $query, focus: $searching,
          cancel: { if !saving { store.creating = false } })
        let servers = store.servers.filter { match($0.name + " " + $0.host) }
        let profiles = store.databaseList.filter {
          match($0["name"].text + " " + $0["engine"].text)
        }
        .map { (id: $0["id"].text, item: $0) }
        List(selection: selection) {
          if !databases {
            ForEach(servers) { item in
              choice(
                item.name, item.username + "@" + item.host + ":" + String(item.port), "server.rack"
              )
              .tag(item.id)
            }
          } else {
            ForEach(profiles, id: \.id) { profile in
              choice(
                profile.item["name"].text, profile.item["engine"].text.uppercased(), "cylinder"
              )
              .tag(profile.id)
            }
          }
        }.listStyle(.sidebar).scrollContentBackground(.hidden)
          .accessibilityLabel(databases ? "数据库列表" : "服务器列表")
          .contextMenu(forSelectionType: String.self) { _ in
          } primaryAction: { ids in
            guard !saving, !databases, let id = ids.first,
              let item = servers.first(where: { $0.id == id })
            else { return }
            connect(item, create: true)
          }
          .overlay {
            if !query.isEmpty && (databases ? profiles.isEmpty : servers.isEmpty) {
              VStack {
                Text("没有匹配结果").foregroundStyle(.secondary)
                Button("清除筛选") { query = "" }
              }
            }
          }
        Group {
          Button("新增服务器", systemImage: "plus") {
            entry = ServerEntry()
            serverID = ""
            databaseID = ""
            addingServer = true
            issue = ""
            databases = false
          }
          Button("添加数据库", systemImage: "plus") { addingDatabase = true }
        }.buttonStyle(.borderless)
      }.padding(.horizontal, 15).padding(.top, 42).padding(.bottom, 15).frame(
        width: WorkLayout.sidebar
      ).disabled(saving)
      VStack(alignment: .leading, spacing: 14) {
        HStack {
          Text("新建任务").font(.title3.weight(.semibold))
          Spacer()
          if !addingServer && server == nil && profile == nil {
            Button("取消") { store.creating = false }.keyboardShortcut(.cancelAction).disabled(saving)
          }
        }.padding(.bottom, 6)
        if !canStart && !addingServer { Spacer(minLength: 0) }
        VStack(alignment: .leading, spacing: 14) {
          if !addingServer && server == nil && profile == nil {
            VStack(spacing: 16) {
              Image(systemName: databases ? "cylinder" : "server.rack")
                .font(.system(size: 26, weight: .medium))
                .foregroundStyle(Color.accentColor)
                .frame(width: 56, height: 56)
                .background(
                  RoundedRectangle(cornerRadius: 14)
                    .fill(Color.accentColor.opacity(0.10))
                )
              VStack(spacing: 6) {
                Text(
                  databases
                    ? (store.databaseList.isEmpty ? "还没有已保存的数据库" : "选择一个数据库开始查询")
                    : (store.servers.isEmpty ? "还没有已保存的服务器" : "选择一台服务器开始任务")
                )
                .font(.title3.weight(.semibold))
                Text(
                  databases
                    ? "支持 MySQL、PostgreSQL、SQLite 与 Redis，支持只读校验与结构浏览。"
                    : "添加或从左侧点选 SSH 服务器，即可启动巡检、查看服务、排查日志或执行部署。"
                )
                .font(.callout)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 380)
              }

              if !databases && !store.servers.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                  ForEach(store.servers.prefix(4)) { item in
                    Button {
                      serverID = item.id
                    } label: {
                      HStack(spacing: 10) {
                        Image(systemName: "server.rack")
                          .foregroundStyle(.secondary)
                          .frame(width: 20)
                        VStack(alignment: .leading, spacing: 1) {
                          Text(item.name).font(.callout.weight(.medium))
                          Text("\(item.username)@\(item.host):\(item.port)")
                            .font(.caption.monospaced())
                            .foregroundStyle(.secondary)
                        }
                        Spacer()
                        Image(systemName: "chevron.right")
                          .font(.caption.weight(.semibold))
                          .foregroundStyle(.tertiary)
                      }
                      .padding(.horizontal, 12)
                      .padding(.vertical, 8)
                      .background(
                        RoundedRectangle(cornerRadius: 10)
                          .fill(Color.primary.opacity(0.035))
                      )
                      .overlay(
                        RoundedRectangle(cornerRadius: 10)
                          .stroke(Color.primary.opacity(0.08), lineWidth: 1)
                      )
                      .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                  }
                }
                .frame(maxWidth: 380)
              } else if databases && !store.databaseList.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                  ForEach(Array(store.databaseList.prefix(4).enumerated()), id: \.offset) { _, db in
                    Button {
                      databaseID = db["id"].text
                    } label: {
                      HStack(spacing: 10) {
                        Image(systemName: "cylinder")
                          .foregroundStyle(.secondary)
                          .frame(width: 20)
                        VStack(alignment: .leading, spacing: 1) {
                          Text(db["name"].text).font(.callout.weight(.medium))
                          Text(db["engine"].text.uppercased())
                            .font(.caption.monospaced())
                            .foregroundStyle(.secondary)
                        }
                        Spacer()
                        Image(systemName: "chevron.right")
                          .font(.caption.weight(.semibold))
                          .foregroundStyle(.tertiary)
                      }
                      .padding(.horizontal, 12)
                      .padding(.vertical, 8)
                      .background(
                        RoundedRectangle(cornerRadius: 10)
                          .fill(Color.primary.opacity(0.035))
                      )
                      .overlay(
                        RoundedRectangle(cornerRadius: 10)
                          .stroke(Color.primary.opacity(0.08), lineWidth: 1)
                      )
                      .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                  }
                }
                .frame(maxWidth: 380)
              }

              Button(databases ? "添加数据库" : "新增服务器", systemImage: "plus") {
                if databases { addingDatabase = true } else { addingServer = true }
              }
              .buttonStyle(.borderedProminent)
              .controlSize(.large)
              .padding(.top, 2)
            }
            .frame(maxWidth: .infinity)
          } else if let p = profile {
            Label(p["name"].text, systemImage: "cylinder").font(.title2.bold())
            LabeledContent("引擎", value: p["engine"].text.uppercased())
            LabeledContent("数据库", value: p["default_database"].text)
            Text("查询前会显示原文供你确认。默认只在本机展示结果，可逐次授权模型分析样本。").foregroundStyle(.secondary)
          } else if let server {
            Text(server.name).font(.headline)
            GroupBox {
              VStack(spacing: 18) {
                LabeledContent("主机", value: server.host)
                LabeledContent("端口", value: String(server.port))
                LabeledContent("用户名", value: server.username)
              }.padding(12).frame(maxWidth: .infinity)
            }
            HStack {
              if let session = store.sessions[server.id] {
                Button("断开连接") { disconnect(server, session) }
              } else {
                Button("测试连接") { test(server) }
                Button("编辑服务器") { edit(server) }
              }
            }.disabled(saving)
            if store.sessions[server.id] != nil {
              Label("已连接", systemImage: "checkmark.circle").foregroundStyle(.green)
            }
          } else {
            Label(entry.id.isEmpty ? "新增服务器" : "编辑服务器", systemImage: "server.rack").font(
              .title2.bold())
            ServerFields(store: store, entry: $entry, issue: $issue).disabled(saving)
          }
          if tested { Label("连接测试通过", systemImage: "checkmark.circle").foregroundStyle(.green) }
          if !issue.isEmpty {
            ScrollView { WorkIssue(issue).textSelection(.enabled) }.frame(
              maxHeight: 90)
          }
          HStack {
            if saving {
              ProgressView().controlSize(.small)
              Text("正在连接…")
            }
            if addingServer { Button("测试连接") { test(nil) }.disabled(saving || !entry.valid) }
            Spacer()
            if profile != nil || server != nil || addingServer {
              Button("取消") { store.creating = false }.keyboardShortcut(.cancelAction).disabled(
                saving)
              Button(addingServer ? "保存并新建任务" : "新建任务") { create() }.keyboardShortcut(
                .defaultAction
              ).disabled(saving || !canStart)
            }
          }
        }.frame(maxWidth: 680).frame(maxWidth: .infinity)
        Spacer(minLength: 0)
      }.padding(22).frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color(nsColor: WorkChatColor.canvas))
        .clipShape(RoundedRectangle(cornerRadius: 12))
        .overlay(
          RoundedRectangle(cornerRadius: 12)
            .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
        .padding(.top, 6)
        .padding(.trailing, 6)
        .padding(.bottom, 6)
    }
    .onAppear {
      searching = true
      if let id = store.editingServer, let target = store.servers.first(where: { $0.id == id }) {
        store.editingServer = nil
        edit(target)
      }
    }
    .onChange(of: serverID) { _, _ in tested = false }
    .onChange(of: addingServer) { _, _ in tested = false }
    .onChange(of: entry) { _, _ in tested = false }
    .sheet(isPresented: $addingDatabase) {
      ConnectionForm(store: store) {
        store.perform {
          let old = Set(store.databaseList.map { $0["id"].text })
          store.databaseList = try await store.runtime.call("db_profile_list").list
          if let new = store.databaseList.first(where: { !old.contains($0["id"].text) }) {
            serverID = ""
            addingServer = false
            databases = true
            databaseID = new["id"].text
          }
        }
      }
    }
  }
  private var selection: Binding<String?> {
    Binding(
      get: {
        let id = databases ? databaseID : serverID
        return id.isEmpty ? nil : id
      },
      set: { id in
        guard !saving, let id else { return }
        serverID = databases ? "" : id
        databaseID = databases ? id : ""
        addingServer = false
        issue = ""
      })
  }
  func choice(_ name: String, _ detail: String, _ icon: String) -> some View {
    Label {
      VStack(alignment: .leading) {
        Text(name).lineLimit(1)
        Text(detail).font(.callout.monospaced()).foregroundStyle(.secondary).lineLimit(1)
          .truncationMode(.middle)
      }
    } icon: {
      Image(systemName: icon)
    }.help(name + "\n" + detail)
  }
  func restoreDraft() {
    if !store.initialDraft.isEmpty {
      store.draft = store.initialDraft
      store.initialDraft = ""
    }
    Task {
      await Task.yield()
      store.focusInput()
    }
  }
  func match(_ text: String) -> Bool {
    query.isEmpty || text.localizedCaseInsensitiveContains(query)
  }
  func create() {
    if let profile {
      store.newDatabaseChat(profile)
      restoreDraft()
      return
    }
    connect(server, create: true)
  }
  func edit(_ server: Server) {
    saving = true
    Task {
      defer { saving = false }
      do {
        let value = try await store.runtime.call("server_get", ["id": .string(server.id)])
        entry = try ServerEntry.edit(value)
        addingServer = true
        serverID = ""
        issue = ""
      } catch { issue = error.localizedDescription }
    }
  }
  func disconnect(_ server: Server, _ session: String) {
    guard
      !store.chats.contains(where: {
        $0.serverId == server.id
          && ($0.current?.active == true || store.loading.contains($0.id)
            || store.uploading.contains($0.id))
      })
    else {
      issue = "请先结束该服务器上的任务。"
      return
    }
    guard let window = NSApp.keyWindow else { return }
    saving = true
    Task {
      defer { saving = false }
      let alert = NSAlert()
      alert.messageText = "断开与「\(server.name)」的连接？"
      alert.informativeText = "此服务器的终端和实时日志也会关闭。"
      alert.addButton(withTitle: "取消")
      alert.addButton(withTitle: "断开连接")
      guard await alert.beginSheetModal(for: window) == .alertSecondButtonReturn else { return }
      do {
        try await store.runtime.call("ssh_disconnect", ["sessionId": .string(session)])
        if store.sessions[server.id] == session { store.sessions[server.id] = nil }
        issue = ""
      } catch { issue = error.localizedDescription }
    }
  }
  func test(_ server: Server?) {
    saving = true
    tested = false
    issue = ""
    Task {
      defer { saving = false }
      do {
        let draft: JSON
        if let server {
          if server.credential_id != nil {
            draft = .null
          } else {
            let login = try await SSHLogin.ask(server: server, runtime: store.runtime)
            let record = try await store.runtime.call("server_get", ["id": .string(server.id)])
            var fields: Args = [
              "host": .string(server.host), "port": .int(Int64(server.port)),
              "username": .string(server.username), "proxyJumpId": record["proxy_jump_id"],
            ]
            try login.apply(to: &fields)
            draft = .object(fields)
          }
        } else {
          draft = try entry.connectionDraft()
        }
        let id = server?.id ?? entry.id
        for _ in 0..<3 {
          let response = try await store.runtime.call(
            "server_test_connection",
            ["serverId": id.isEmpty ? .null : .string(id), "draft": draft])
          let host = server?.host ?? draft["host"].text
          guard response["host"].text == host,
            response["port"].text == String(server?.port ?? entry.port)
          else { throw WorkError("连接目标已变化，请重新核对。") }
          if response["status"] == "connected" {
            tested = true
            return
          }
          try await store.verifyHostIdentity(response)
        }
        throw WorkError("无法确认主机身份")
      } catch is CancellationError { issue = "已取消连接。" } catch { issue = error.localizedDescription }
    }
  }
  func connect(_ server: Server?, create: Bool) {
    saving = true
    issue = ""
    Task {
      defer { saving = false }
      do {
        let endpoint: Server
        let login = server == nil ? entry.oneTime : nil
        if let server {
          endpoint = server
        } else {
          endpoint = try await entry.save(in: store)
          serverID = endpoint.id
          addingServer = false
          entry = ServerEntry()
        }
        _ = try await store.connect(endpoint, login: login)
        if create {
          store.newChat(endpoint)
          restoreDraft()
        }
      } catch is CancellationError { issue = "已取消连接。" } catch { issue = error.localizedDescription }
    }
  }
}
