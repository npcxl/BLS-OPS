import SwiftUI

struct NewChat: View {
  @Bindable var store: Workspace
  @State var serverID = ""
  @State var query = ""
  @State var name = ""
  @State var host = ""
  @State var user = ""
  @State var password = ""
  @State var port = 22
  @State var issue = ""
  @State var saving = false
  @State var addingDatabase = false
  @State var databaseID = ""
  var profile: JSON? { store.databaseList.first { $0["id"].text == databaseID } }
  var server: Server? { store.servers.first { $0.id == serverID } }
  var canStart: Bool {
    profile != nil || server != nil
      || (!name.isEmpty && !host.isEmpty && !user.isEmpty && !password.isEmpty
        && (1...65535).contains(port))
  }
  var body: some View {
    HStack(spacing: 0) {
      VStack(alignment: .leading, spacing: 14) {
        Text("新建任务").font(.title2.bold())
        TextField("搜索服务器或数据库", text: $query).textFieldStyle(.roundedBorder)
        List {
          Section("服务器") {
            ForEach(store.servers.filter { match($0.name + " " + $0.host) }) { s in
              Button {
                serverID = s.id
                databaseID = ""
                issue = ""
              } label: {
                HStack {
                  Label(s.name, systemImage: "server.rack")
                  Spacer()
                  if s.id == serverID { Image(systemName: "checkmark").foregroundStyle(.tint) }
                }.contentShape(Rectangle())
              }
            }
            Button("新增服务器", systemImage: "plus") {
              serverID = ""
              databaseID = ""
              issue = ""
            }
          }
          Section("数据库") {
            ForEach(store.databaseList.indices, id: \.self) { i in
              let p = store.databaseList[i]
              if match(p["name"].text + " " + p["engine"].text) {
                Button {
                  databaseID = p["id"].text
                  serverID = ""
                  issue = ""
                } label: {
                  HStack {
                    Label(p["name"].text, systemImage: "cylinder")
                    Spacer()
                    if p["id"].text == databaseID {
                      Image(systemName: "checkmark").foregroundStyle(.tint)
                    }
                  }.contentShape(Rectangle())
                }
              }
            }
            Button("添加数据库", systemImage: "plus") { addingDatabase = true }
          }
        }.buttonStyle(.plain).listStyle(.sidebar).scrollContentBackground(.hidden)
        Button("体验对话演示", systemImage: "play.circle") {
          store.creating = false
          store.startDemo()
        }.buttonStyle(.link)
      }.padding(18).frame(width: 250).disabled(saving)
      Divider()
      VStack(alignment: .leading, spacing: 16) {
        if let p = profile {
          Label(p["name"].text, systemImage: "cylinder").font(.title2.bold())
          LabeledContent("引擎", value: p["engine"].text.uppercased())
          LabeledContent("数据库", value: p["default_database"].text)
          Text("查询前会显示原文供你确认。查询结果仅在本机展示，可以手动引用到对话。").foregroundStyle(.secondary)
        } else if let server {
          Label(server.name, systemImage: "server.rack").font(.title2.bold())
          LabeledContent("主机地址", value: server.host)
          LabeledContent("SSH 端口", value: String(server.port))
          LabeledContent("用户名", value: server.username)
          Text("创建时连接服务器。首次连接请核对主机指纹。").foregroundStyle(.secondary)
        } else {
          Label("新增服务器", systemImage: "server.rack").font(.title2.bold())
          Form {
            TextField("名称", text: $name)
            TextField("主机地址", text: $host)
            TextField("SSH 端口", value: $port, format: .number.grouping(.never))
            TextField("用户名", text: $user)
            SecureField("密码", text: $password)
          }.disabled(saving)
          Text("密码保存在系统钥匙串。保存后将连接服务器并核对主机指纹。").font(.callout).foregroundStyle(.secondary)
        }
        Spacer()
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
          Button("取消") { store.creating = false }.keyboardShortcut(.cancelAction).disabled(saving)
          Button(issue.isEmpty ? "新建任务" : "重试") { create() }.keyboardShortcut(.defaultAction)
            .disabled(saving || !canStart)
        }
      }.padding(24).frame(maxWidth: .infinity, maxHeight: .infinity).background(
        Color(nsColor: .textBackgroundColor))
    }.frame(width: 690, height: 436)
      .interactiveDismissDisabled(saving)
      .onAppear {
        databaseID = store.chat?.database?.id ?? ""
        if databaseID.isEmpty { serverID = store.server?.id ?? store.servers.first?.id ?? "" }
      }
      .sheet(isPresented: $addingDatabase) {
        ConnectionForm(store: store) {
          store.perform {
            let old = Set(store.databaseList.map { $0["id"].text })
            store.databaseList = try await store.runtime.call("db_profile_list").list
            if let new = store.databaseList.first(where: { !old.contains($0["id"].text) }) {
              serverID = ""
              databaseID = new["id"].text
            }
          }
        }
      }
  }
  func match(_ text: String) -> Bool {
    query.isEmpty || text.localizedCaseInsensitiveContains(query)
  }
  func create() {
    if let profile {
      store.newDatabaseChat(profile)
      return
    }
    saving = true
    issue = ""
    Task {
      defer { saving = false }
      do {
        let endpoint: Server
        if let server {
          endpoint = server
        } else {
          endpoint = try await saveServer()
          serverID = endpoint.id
          password = ""
        }
        _ = try await store.connect(endpoint)
        store.newChat(endpoint)
      } catch is CancellationError { issue = "已取消连接。" } catch { issue = error.localizedDescription }
    }
  }
  func saveServer() async throws -> Server {
    let cred: Args = [
      "id": .string(UUID().uuidString), "name": .string(name), "username": .string(user),
      "credential_type": "password", "created_at": .now, "updated_at": .now,
    ]
    let saved = try await store.runtime.call(
      "credential_save", ["credential": .object(cred), "secret": .string(password)])
    let row: Args = [
      "id": .string(UUID().uuidString), "name": .string(name), "host": .string(host),
      "username": .string(user), "port": .int(Int64(port)), "credential_id": saved["id"],
      "tags": .array([]), "favorite": false, "status": "disconnected", "created_at": .now,
      "updated_at": .now,
    ]
    do {
      let server = try await store.runtime.invoke(
        "server_save", ["server": .object(row)], as: Server.self)
      store.servers.append(server)
      return server
    } catch {
      _ = try? await store.runtime.call(
        "credential_delete", ["id": saved["id"], "force": false])
      throw error
    }
  }
}
