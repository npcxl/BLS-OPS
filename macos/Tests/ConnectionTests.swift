import AppKit
import XCTest

@testable import BLSWork

// No endpoint, token, request body or terminal output should enter a test
// report. Only an explicit invocation of test-connections.sh may connect.
@MainActor final class ConnectionTests: XCTestCase {
  private struct CheckFailed: Error {}
  private var stage = "configuration"
  private let env = ProcessInfo.processInfo.environment
  func testConfiguredEndpoint() async throws {
    guard let mode = env["WORK_CONNECTION_TEST"], let root = env["WORK_TEST_DIR"] else {
      throw XCTSkip("Opt in with macos/Scripts/test-connections.sh")
    }
    let home = URL(fileURLWithPath: root)
    guard home.lastPathComponent.hasPrefix("work-connections."),
      env["HOME"] == root, env["CFFIXED_USER_HOME"] == root,
      FileManager.default.fileExists(atPath: home.appending(path: "work-test.marker").path)
    else { return XCTFail("Test requires a private HOME") }
    let store = Workspace()
    do {
      if mode == "https" {
        try await checkURLs()
        return
      }
      stage = "temporary workspace"
      await store.open(at: home.appending(path: "state"))
      guard store.ready, store.providers.isEmpty, store.servers.isEmpty else { throw CheckFailed() }
      switch mode {
      case "ssh": _ = try await probeSSH(store)
      case "work":
        let receipt = try await probeSSH(store)
        await store.shutdown()
        let isolated = Workspace()
        await isolated.open(at: home.appending(path: "isolated"))
        do {
          try await exerciseAgent(isolated, home: home, receipt: receipt)
        } catch {
          await isolated.shutdown()
          throw error
        }
        await isolated.shutdown()
        return
      case "openai": try await probeModel(store)
      default: throw CheckFailed()
      }
    } catch { XCTFail("Check failed during \(stage). Details withheld to protect credentials.") }
    if store.ready { await store.shutdown() }
  }

  private func checkURLs() async throws {
    let hosts = (env["WORK_HTTPS_HOSTS"] ?? "").split(separator: ",")
    guard !hosts.isEmpty, hosts.count <= 5 else { throw CheckFailed() }
    let config = URLSessionConfiguration.ephemeral
    config.httpCookieStorage = nil
    config.urlCredentialStorage = nil
    config.timeoutIntervalForRequest = 12
    let session = URLSession(configuration: config, delegate: NoRedirect(), delegateQueue: nil)
    defer { session.invalidateAndCancel() }
    for (number, name) in hosts.enumerated() {
      stage = "HTTPS HEAD \(number+1)"
      guard
        name.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "." || $0 == "-") }),
        let url = URL(string: "https://\(name)/")
      else { throw CheckFailed() }
      var request = URLRequest(url: url)
      request.httpMethod = "HEAD"
      let (_, raw) = try await session.data(for: request)
      guard let response = raw as? HTTPURLResponse else { throw CheckFailed() }
      print("HTTPS \(number+1) status \(response.statusCode)")
      guard (200..<400).contains(response.statusCode) else { throw CheckFailed() }
    }
  }

  private func probeSSH(_ store: Workspace) async throws -> String {
    guard let host = env["WORK_SSH_HOST"], let username = env["WORK_SSH_USER"],
      let pin = env["WORK_SSH_FINGERPRINT"], pin.hasPrefix("SHA256:"), pin.count == 50,
      let port = Int(env["WORK_SSH_PORT"] ?? "22"), (1...65535).contains(port)
    else { throw CheckFailed() }
    var entry = ServerEntry(
      name: "SSH test", host: host, port: port, username: username, remember: false)
    if let path = env["WORK_SSH_KEY_FILE"] {
      stage = "private key import"
      let file = try await store.runtime.call(
        "credential_read_private_key_file", ["path": .string(path)])
      entry.method = .privateKey
      entry.secret = file["content"].text
      entry.passphrase = env["WORK_SSH_PASSPHRASE"] ?? ""
    } else {
      entry.secret = env["WORK_SSH_PASSWORD"] ?? ""
    }
    guard let auth = entry.oneTime else { throw CheckFailed() }
    stage = "server metadata"
    let endpoint = try await entry.save(in: store)
    guard endpoint.credential_id == nil else { throw CheckFailed() }
    let sid = UUID().uuidString
    var args: Args = ["sessionId": .string(sid), "serverId": .string(endpoint.id)]
    try auth.apply(to: &args)
    stage = "SSH host key verification"
    let challenge = try await store.runtime.call("ssh_connect_monitor", args)
    guard challenge["status"] == "host_key_unknown", challenge["fingerprint"].text == pin,
      challenge["challenge_host"].text == host, challenge["challenge_port"].text == String(port)
    else { throw CheckFailed() }
    try await store.runtime.call(
      "known_host_trust",
      [
        "host": challenge["challenge_host"], "port": challenge["challenge_port"],
        "fingerprint": challenge["fingerprint"], "fingerprintType": challenge["fingerprint_type"],
        "trust": true,
      ])
    stage = "SSH authentication"
    let result = try await store.runtime.call("ssh_connect_monitor", args)
    guard result["status"] == "connected", result["session_id"].text == sid,
      result["fingerprint"].text == pin
    else { throw CheckFailed() }
    store.sessions[endpoint.id] = sid
    store.newChat(endpoint)
    store.permission = "readonly"
    stage = "SSH exec"
    let token = UUID().uuidString
    let response = try await store.runtime.call(
      "ssh_exec",
      [
        "sessionId": .string(sid), "command": .string("printf '%s' '" + token + "'"),
        "timeoutMs": 10000,
      ])
    guard response["stdout"].text == token, response["exit_code"] == 0 else { throw CheckFailed() }
    stage = "SFTP"
    let path = try await store.runtime.call("sftp_open", ["sessionId": .string(sid)])
    guard path.text.hasPrefix("/") else { throw CheckFailed() }
    stage = "terminal"
    let shell = UUID().uuidString
    let events = store.runtime.bus.stream()
    var received = false
    let listener = Task {
      for await event in events {
        if case .bytes(let id, let data) = event, id == shell, !data.isEmpty {
          received = true
          return
        }
      }
    }
    defer { listener.cancel() }
    try await store.runtime.call(
      "ssh_shell_open",
      ["sessionId": .string(sid), "shellId": .string(shell), "cols": 90, "rows": 30])
    await store.runtime.resize(shell, to: try XCTUnwrap(PTYSize(cols: 110, rows: 38)))
    for _ in 0..<80 {
      if received { break }
      try await Task.sleep(for: .milliseconds(100))
    }
    try await store.runtime.call("ssh_shell_close", ["shellId": .string(shell)])
    try await store.runtime.call("ssh_disconnect", ["sessionId": .string(sid)])
    guard received, try await store.runtime.call("credential_list").list.isEmpty else {
      throw CheckFailed()
    }
    return response["stdout"].text
  }

  private func installProvider(_ store: Workspace, check: Bool) async throws -> JSON {
    guard let key = env["OPENAI_API_KEY"], !key.isEmpty else { throw CheckFailed() }
    let model = env["OPENAI_MODEL"] ?? "gpt-4.1-mini"
    // Use a fixed official endpoint with a disposable, isolated provider.
    let config: Args = [
      "name": "OpenAI test", "base_url": "https://api.openai.com/v1",
      "provider_kind": "openai_compatible", "model": .string(model), "api_key": .string(key),
      "enabled": true, "is_default": true, "timeout_seconds": 45,
      "max_output_tokens": check ? 256 : 1024,
    ]
    if check {
      stage = "model connection"
      let test = try await store.runtime.call(
        "ai_provider_test_draft", ["request": .object(config)])
      guard test["ok"].flag else { throw CheckFailed() }
    }
    stage = "temporary model configuration"
    let saved = try await store.runtime.call("ai_provider_save", ["request": .object(config)])
    try await store.refresh()
    return saved
  }

  private func probeModel(_ store: Workspace) async throws {
    let saved = try await installProvider(store, check: true)
    let marker = "WORK-" + String(UUID().uuidString.prefix(8))
    let thread = store.sideThread("test")
    thread.draft = "Reply with exactly this string and nothing else: " + marker
    stage = "native streaming chat"
    thread.send(store)
    for _ in 0..<500 where thread.pending != nil { try await Task.sleep(for: .milliseconds(100)) }
    let answered =
      thread.turns.last?.status == "success"
      && thread.turns.last?.answer.trimmingCharacters(in: .whitespacesAndNewlines) == marker
    if thread.pending != nil { thread.stop(store) }
    try await store.runtime.call("ai_provider_delete", ["id": saved["id"], "deleteSecret": true])
    guard answered else { throw CheckFailed() }
  }
}

private final class NoRedirect: NSObject, URLSessionTaskDelegate {
  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
    completionHandler: @escaping @Sendable (URLRequest?) -> Void
  ) {
    completionHandler(nil)
  }
}

// The only server output that crosses into this second workspace is a
// locally generated UUID already checked for equality by probeSSH.
extension ConnectionTests {
  private func waitFor(_ store: Workspace, _ label: String, until ready: () -> Bool) async throws {
    stage = label
    for _ in 0..<550 {
      if ready() {
        print("Stage " + label + " passed")
        return
      }
      guard store.error == nil, store.cardFailures.isEmpty,
        store.chat?.current?.status != "failed"
      else { throw CheckFailed() }
      try await Task.sleep(for: .milliseconds(100))
    }
    throw CheckFailed()
  }

  private func exerciseAgent(_ store: Workspace, home: URL, receipt: String) async throws {
    _ = NSApplication.shared
    stage = "isolated workspace"
    guard UUID(uuidString: receipt) != nil, store.ready, store.servers.isEmpty,
      store.providers.isEmpty, store.chats.isEmpty,
      let port = Int(try String(contentsOf: home.appending(path: "port"), encoding: .utf8)),
      (1...65535).contains(port)
    else { throw CheckFailed() }
    let server = try await ServerEntry(
      name: "隔离测试环境", host: "127.0.0.1", port: port,
      username: "opsuser", secret: "opspass"
    ).save(in: store)
    let challenge = try await store.runtime.call(
      "ssh_connect_monitor", ["serverId": .string(server.id), "sessionId": "virtual"])
    guard challenge["status"] == "host_key_unknown", challenge["challenge_host"] == "127.0.0.1",
      challenge["challenge_port"].text == String(port)
    else { throw CheckFailed() }
    try await store.runtime.call(
      "known_host_trust",
      [
        "host": challenge["challenge_host"], "port": challenge["challenge_port"],
        "fingerprint": challenge["fingerprint"], "fingerprintType": challenge["fingerprint_type"],
        "trust": true,
      ])
    let session = try await store.connect(server)
    let provider = try await installProvider(store, check: false)
    store.newChat(server)
    store.permission = "ask"
    store.edit(store.selected) { $0.title = "创建并核验临时目录" }
    store.draft = """
      连接校验码 \(receipt.prefix(8))。请先用 ask_user 工具让我单选「测试环境」或「预发布环境」。收到回答后只回复所选环境和校验码，先不执行命令。
      """
    store.submit()
    try await waitFor(store, "question") { store.snapshot?.pendingQuestion != nil }
    guard let question = store.snapshot?.pendingQuestion, question["kind"] == "single",
      let first = question["options"].list.firstIndex(where: { $0["label"].text.contains("测试") })
    else { throw CheckFailed() }
    let current = store.selected
    store.newChat(server)
    let denied = store.selected
    store.edit(denied) { $0.title = "拒绝写入后核对目录" }
    store.choose(current)
    stage = "question shortcuts"
    try await exerciseWindow(store, "ModelQuestion", choice: first + 1)
    try await waitFor(store, "selection") { store.chat?.current?.status == "success" }
    guard store.chat?.current?.answer.contains(receipt.prefix(8)) == true else {
      throw CheckFailed()
    }

    // A denial is final within its conversation. Use the other tab for
    // the negative case so it cannot seed a conflicting approval history.
    for allow in [false, true] {
      store.choose(allow ? current : denied)
      let text =
        allow
        ? "在测试环境中创建并核验临时目录。请先调用 run_shell 执行 mkdir /tmp/work-approval-fixture（写入）。成功后单独调用 run_shell 执行 ls -ld /tmp/work-approval-fixture（只读），简短说明核验结果。"
        : "请用 run_shell 执行 mkdir /tmp/work-approval-fixture，在测试环境中创建目录。如果被拒绝，请停止。"
      let count = store.chat?.turns.count ?? 0
      store.submit(override: text)
      try await waitFor(store, allow ? "create request" : "deny request") {
        store.chat?.turns.count == count + 1
          && (store.snapshot?.pendingApproval != nil || store.snapshot?.pendingQuestion != nil
            || store.chat?.current?.active == false)
      }
      stage =
        store.snapshot?.pendingQuestion != nil
        ? "unexpected follow-up question"
        : store.snapshot?.pendingApproval == nil
          ? "model completed without requesting approval" : "command check"
      guard let item = store.snapshot?.pendingApproval, item["tool"] == "run_shell",
        item["command"].text == "mkdir /tmp/work-approval-fixture"
      else { throw CheckFailed() }
      stage = "approval shortcuts"
      try await exerciseWindow(store, allow ? "ModelApproval" : "ModelDeny", choice: allow ? 2 : 1)
      try await waitFor(store, allow ? "execution" : "denial") {
        store.chat?.current?.status == "success"
      }
      stage = "virtual filesystem and tool result"
      let entries = try await store.runtime.call(
        "sftp_list_dir",
        ["sessionId": .string(session), "path": "/tmp"])
      guard
        entries["entries"].list.contains(where: { $0["name"] == "work-approval-fixture" }) == allow,
        let step = store.chat?.current?.steps.first(where: { $0["tool"] == "run_shell" }),
        allow ? step["exitCode"] == 0 : step["blocked"] == "user_denied"
      else { throw CheckFailed() }
    }
    stage = "verified receipt"
    guard let turn = store.chat?.current, turn.outcome?["level"] == "verified",
      turn.steps.contains(where: {
        $0["risk"] == "read" && $0["exitCode"] == 0
          && $0["stdout"].text.contains("/tmp/work-approval-fixture")
      })
    else { throw CheckFailed() }
    print("Stage verified receipt passed")
    try await exerciseWindow(store, "ModelReceipt")
    try await store.runtime.call(
      "ai_provider_delete", ["id": provider["id"], "deleteSecret": true])
    try await store.runtime.call("ssh_disconnect", ["sessionId": .string(session)])
  }
}
