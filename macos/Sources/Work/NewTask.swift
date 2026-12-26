import SwiftUI

struct NewChat: View {
  @Bindable var store: Workspace
  @State var serverID = ""
  @State var query = ""
  @State var entry = ServerEntry()
  @State var issue = ""
  @State var saving = false
  @State var addingDatabase = false
  @State var addingServer = false
  @State var databases = false
  @FocusState private var searching: Bool
  @State var databaseID = ""
  var profile: JSON? { store.databaseList.first { $0["id"].text == databaseID } }
  var server: Server? { store.servers.first { $0.id == serverID } }
  var canStart: Bool {
    profile != nil || server != nil
      || (addingServer && entry.valid)
  }
  var body: some View {
    HStack(spacing: 0) {
      VStack(alignment: .leading, spacing: 14) {
        Text(databases ? "选择数据库" : "选择服务器").font(.headline)
        TextField(databases ? "搜索数据库…" : "搜索服务器…", text: $query).textFieldStyle(.roundedBorder)
          .focused($searching)
        ScrollView {
          LazyVStack(alignment: .leading, spacing: 6) {
            if !databases {
              ForEach(store.servers.filter { match($0.name + " " + $0.host) }) { item in
                Button {
                  serverID = item.id
                  databaseID = ""
                  addingServer = false
                  issue = ""
                } label: {
                  choice(
                    item.name, item.username + "@" + item.host + ":" + String(item.port),
                    "server.rack", serverID == item.id)
                }.buttonStyle(.plain)
                  .simultaneousGesture(
                    TapGesture(count: 2).onEnded { if !saving { connect(item, create: true) } })
              }
            } else {
              ForEach(store.databaseList.indices, id: \.self) { i in
                let item = store.databaseList[i]
                if match(item["name"].text + " " + item["engine"].text) {
                  Button {
                    databaseID = item["id"].text
                    serverID = ""
                    addingServer = false
                    issue = ""
                  } label: {
                    choice(
                      item["name"].text, item["engine"].text.uppercased(), "cylinder",
                      databaseID == item["id"].text)
                  }.buttonStyle(.plain)
                }
              }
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
          Button(databases ? "选择服务器" : "选择数据库", systemImage: databases ? "server.rack" : "cylinder")
          {
            databases.toggle()
            query = ""
            issue = ""
            databaseID = ""
            serverID = ""
            addingServer = false
            searching = true
          }
          Button("体验对话演示", systemImage: "play.circle") {
            store.creating = false
            store.startDemo()
          }
        }.buttonStyle(.plain).foregroundStyle(.secondary)
      }.padding(15).frame(width: 275).disabled(saving)
      VStack(alignment: .leading, spacing: 14) {
        HStack {
          Text("新建任务").font(.title3.weight(.semibold))
          Spacer()
          Button("取消", systemImage: "xmark") { store.creating = false }.buttonStyle(.plain)
            .keyboardShortcut(.cancelAction).disabled(saving)
        }.padding(.bottom, 6)
        Spacer(minLength: 0)
        VStack(alignment: .leading, spacing: 14) {
          if !addingServer && server == nil && profile == nil {
            VStack(spacing: 14) {
              Image(systemName: databases ? "cylinder" : "server.rack").font(.system(size: 25))
                .foregroundStyle(.secondary)
              Text(databases ? "选择数据库" : "选择服务器").foregroundStyle(.secondary)
              if (!databases && store.servers.isEmpty) || (databases && store.databaseList.isEmpty)
              {
                Button(databases ? "添加数据库" : "新增服务器", systemImage: "plus") {
                  if databases { addingDatabase = true } else { addingServer = true }
                }
              } else {
                Button("取消") { store.creating = false }
              }
            }.frame(maxWidth: .infinity)
          } else if let p = profile {
            Label(p["name"].text, systemImage: "cylinder").font(.title2.bold())
            LabeledContent("引擎", value: p["engine"].text.uppercased())
            LabeledContent("数据库", value: p["default_database"].text)
            Text("查询前会显示原文供你确认。默认只在本机展示结果，可逐次授权模型分析样本。").foregroundStyle(.secondary)
          } else if let server {
            Label(server.name, systemImage: "server.rack").font(.title2.bold())
            LabeledContent("主机地址", value: server.host)
            LabeledContent("SSH 端口", value: String(server.port))
            LabeledContent("用户名", value: server.username)
            if server.credential_id == nil {
              Label("使用一次性认证，重连时需要重新提供密码或私钥", systemImage: "key").font(.callout)
            }
            Text("创建时连接服务器。首次连接请核对主机指纹。").foregroundStyle(.secondary)
            HStack {
              if let session = store.sessions[server.id] {
                Button("断开连接") { disconnect(server, session) }
              } else {
                Button("测试连接") { connect(server, create: false) }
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
          if !issue.isEmpty {
            ScrollView { Text(issue).foregroundStyle(.red).textSelection(.enabled) }.frame(
              maxHeight: 90)
          }
          HStack {
            if saving {
              ProgressView().controlSize(.small)
              Text("正在连接…")
            }
            Spacer()
            if profile != nil || server != nil || addingServer {
              Button(addingServer ? "保存并新建任务" : "新建任务") { create() }.keyboardShortcut(
                .defaultAction
              ).disabled(saving || !canStart)
            }
          }
        }.frame(maxWidth: 550).frame(maxWidth: .infinity)
        Spacer(minLength: 0)
      }.padding(22).frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color(nsColor: .textBackgroundColor)).clipShape(
          UnevenRoundedRectangle(topLeadingRadius: 14))
    }
    .onAppear { searching = true }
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
  func choice(_ name: String, _ detail: String, _ icon: String, _ chosen: Bool) -> some View {
    HStack(spacing: 9) {
      Image(systemName: icon).foregroundStyle(.secondary)
      VStack(alignment: .leading, spacing: 3) {
        Text(name).lineLimit(1)
        Text(detail).font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(1)
          .truncationMode(.middle)
      }
      Spacer(minLength: 0)
      if chosen { Image(systemName: "checkmark").foregroundStyle(.tint) }
    }.padding(7).background(
      chosen ? Color.accentColor.opacity(0.10) : .clear, in: RoundedRectangle(cornerRadius: 7)
    ).contentShape(Rectangle())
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
