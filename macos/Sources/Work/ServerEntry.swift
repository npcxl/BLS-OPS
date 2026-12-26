import SwiftUI

struct ServerEntry: Equatable {
  enum Method: String, CaseIterable {
    case password = "密码"
    case privateKey = "私钥"
    case stored = "已有凭据"
  }
  var existing: JSON = .null
  var name = ""
  var host = ""
  var port = 22
  var username = ""
  var method: Method = .password
  var secret = ""
  var passphrase = ""
  var credential = ""
  var jump = ""
  var environment = "unspecified"
  var keyFile = ""
  var remember = true
  var oneTime: SSHLogin? {
    guard method != .stored, !remember else { return nil }
    if method == .privateKey { return .key(secret, passphrase: passphrase) }
    return .password(secret)
  }
  var id: String { existing["id"].text }
  var valid: Bool {
    [name, host, username].allSatisfy {
      !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }
      && (1...65535).contains(port)
      && (method == .stored ? !credential.isEmpty : !secret.isEmpty)
  }
  static func edit(_ record: JSON) throws -> ServerEntry {
    let s = try record.decode(Server.self)
    return ServerEntry(
      existing: record, name: s.name, host: s.host, port: s.port, username: s.username,
      method: s.credential_id == nil ? .password : .stored, credential: s.credential_id ?? "",
      jump: record["proxy_jump_id"].text, environment: record["environment"].text,
      remember: s.credential_id != nil)
  }
  func connectionDraft() throws -> JSON {
    var args: Args = [
      "host": .string(host.trimmingCharacters(in: .whitespacesAndNewlines)),
      "port": .int(Int64(port)),
      "username": .string(username.trimmingCharacters(in: .whitespacesAndNewlines)),
    ]
    if !jump.isEmpty { args["proxyJumpId"] = .string(jump) }
    switch method {
    case .stored: args["credentialId"] = .string(credential)
    case .password: try SSHLogin.password(secret).apply(to: &args)
    case .privateKey: try SSHLogin.key(secret, passphrase: passphrase).apply(to: &args)
    }
    return .object(args)
  }
  @MainActor func save(in store: Workspace) async throws -> Server {
    guard valid else { throw WorkError("请填写完整的服务器地址和认证信息。") }
    var row = existing.object
    if !id.isEmpty {
      guard
        !store.chats.contains(where: {
          $0.serverId == id
            && ($0.current?.active == true || store.loading.contains($0.id)
              || store.uploading.contains($0.id))
        }), store.sessions[id] == nil, !store.connecting.contains(id)
      else { throw WorkError("服务器仍在使用中，请结束任务并断开连接后再编辑。") }
      let latest = try await store.runtime.call("server_get", ["id": .string(id)])
      guard latest == existing else { throw WorkError("服务器信息已改变，请重新打开编辑窗口。") }
    } else {
      row = [
        "id": .string(UUID().uuidString), "tags": .array([]), "favorite": false,
        "status": "disconnected", "created_at": .now,
      ]
    }
    row["name"] = .string(name.trimmingCharacters(in: .whitespacesAndNewlines))
    row["host"] = .string(host.trimmingCharacters(in: .whitespacesAndNewlines))
    row["port"] = .int(Int64(port))
    row["username"] = .string(username.trimmingCharacters(in: .whitespacesAndNewlines))
    row["proxy_jump_id"] = jump.isEmpty ? .null : .string(jump)
    row["updated_at"] = .now
    row["environment"] = .string(environment)
    var newCredential: JSON?
    if !remember && method != .stored {
      row["credential_id"] = .null
    } else if method == .stored {
      row["credential_id"] = .string(credential)
    } else {
      let cred: Args = [
        "id": .string(UUID().uuidString), "name": row["name"]!, "username": row["username"]!,
        "credential_type": method == .password ? "password" : "private_key",
        "created_at": .now, "updated_at": .now,
      ]
      var args: Args = ["credential": .object(cred), "secret": .string(secret)]
      if method == .privateKey && !passphrase.isEmpty { args["passphrase"] = .string(passphrase) }
      let saved = try await store.runtime.call("credential_save", args)
      newCredential = saved["id"]
      row["credential_id"] = newCredential
    }
    do {
      let server = try await store.runtime.invoke(
        "server_save", ["server": .object(row)], as: Server.self)
      if let i = store.servers.firstIndex(where: { $0.id == server.id }) {
        store.servers[i] = server
      } else {
        store.servers.append(server)
      }
      return server
    } catch {
      if let newCredential {
        _ = try? await store.runtime.call(
          "credential_delete", ["id": newCredential, "force": false])
      }
      throw error
    }
  }
}

struct ServerFields: View {
  let store: Workspace
  @Binding var entry: ServerEntry
  @Binding var issue: String
  @State private var credentials = [JSON]()
  var body: some View {
    Form {
      TextField("名称", text: $entry.name)
      TextField("主机地址", text: $entry.host)
      TextField("SSH 端口", value: $entry.port, format: .number.grouping(.never))
      TextField("用户名", text: $entry.username)
      Picker("认证方式", selection: $entry.method) {
        ForEach(ServerEntry.Method.allCases, id: \.self) { m in Text(m.rawValue).tag(m) }
      }.pickerStyle(.menu).onChange(of: entry.method) { _, _ in
        entry.secret = ""
        entry.passphrase = ""
        entry.keyFile = ""
      }
      switch entry.method {
      case .password: SecureField("密码", text: $entry.secret)
      case .privateKey:
        LabeledContent("SSH 私钥") {
          Button("选择文件…") { selectKey() }
          Text(entry.keyFile.isEmpty ? "可按 ⇧⌘. 显示隐藏文件" : entry.keyFile)
            .foregroundStyle(.secondary).lineLimit(1)
        }
        SecureField("私钥口令", text: $entry.passphrase, prompt: Text("可选"))
      case .stored:
        Picker("凭据", selection: $entry.credential) {
          Text(credentials.isEmpty ? "暂无已保存的凭据" : "请选择").tag("")
          ForEach(credentials.indices, id: \.self) { i in
            let c = credentials[i]
            Text(
              c["name"].text + " · " + c["username"].text
                + (c["credential_type"] == "password" ? " · 密码" : " · 私钥")
            ).tag(c["id"].text)
          }
        }.onChange(of: entry.credential) { _, id in
          if let c = credentials.first(where: { $0["id"].text == id }) {
            entry.username = c["username"].text
          }
        }
      }
      if entry.method != .stored {
        Toggle("保存认证信息到本机加密凭据库", isOn: $entry.remember)
      }
      Picker("环境", selection: $entry.environment) {
        Text("未指定").tag("unspecified")
        Text("开发").tag("development")
        Text("预发布").tag("staging")
        Text("生产").tag("production")
      }
      Picker("跳板机", selection: $entry.jump) {
        Text("直连").tag("")
        ForEach(store.servers.filter { $0.id != entry.id }) { s in Text(s.name).tag(s.id) }
      }
      Text(
        entry.method != .stored && !entry.remember
          ? "只保存服务器地址和用户名。断开连接后需要重新提供认证信息。" : "首次连接时请核对 SSH 主机指纹。"
      ).font(.callout).foregroundStyle(.secondary)
    }.task {
      do { credentials = try await store.runtime.call("credential_list").list } catch {
        issue = error.localizedDescription
      }
    }
  }
  func selectKey() {
    let panel = NSOpenPanel()
    panel.directoryURL = .homeDirectory.appending(path: ".ssh")
    panel.showsHiddenFiles = true
    panel.prompt = "导入私钥"
    guard panel.runModal() == .OK, let url = panel.url else { return }
    Task {
      do {
        let file = try await store.runtime.call(
          "credential_read_private_key_file", ["path": .string(url.path)])
        guard entry.method == .privateKey else { return }
        entry.keyFile = file["file_name"].text
        entry.secret = file["content"].text
        entry.passphrase = ""
        issue = ""
      } catch {
        entry.secret = ""
        entry.keyFile = ""
        issue = error.localizedDescription
      }
    }
  }
}
