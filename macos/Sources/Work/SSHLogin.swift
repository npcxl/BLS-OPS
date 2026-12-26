import AppKit

// A connection attempt can span host-key confirmation. Keep the secret in that
// attempt alone, never in a workspace, a server record or a reconnect cache.
enum SSHLogin: Sendable, CustomStringConvertible, CustomDebugStringConvertible {
  case password(String)
  case key(String, passphrase: String)
  var description: String { "SSHLogin(<redacted>)" }
  var debugDescription: String { description }
  func apply(to args: inout Args) throws {
    switch self {
    case .password(let password):
      guard !password.isEmpty else { throw WorkError("请输入本次登录密码。") }
      args["password"] = .string(password)
    case .key(let key, let passphrase):
      guard !key.isEmpty else { throw WorkError("未读取到 SSH 私钥。") }
      args["privateKey"] = .string(key)
      if !passphrase.isEmpty { args["passphrase"] = .string(passphrase) }
    }
  }
  @MainActor static func ask(server: Server, runtime: OpsRuntime) async throws -> Self {
    guard let window = NSApp?.keyWindow else { throw WorkError("请从主窗口重新连接并提供本次认证信息。") }
    let alert = NSAlert()
    alert.messageText = "一次性 SSH 登录"
    alert.informativeText =
      "\(server.username)@\(server.host):\(server.port)\n输入密码，或填写可选的私钥口令后选择私钥文件。认证信息仅供本次连接使用。"
    let field = NSSecureTextField(frame: NSRect(x: 0, y: 0, width: 335, height: 25))
    field.placeholderString = "登录密码或私钥口令"
    field.alignment = .left
    field.baseWritingDirection = .leftToRight
    alert.accessoryView = field
    alert.addButton(withTitle: "密码登录")
    alert.addButton(withTitle: "选择私钥…")
    alert.addButton(withTitle: "取消").keyEquivalent = "\u{1b}"
    alert.window.initialFirstResponder = field
    defer { field.stringValue = "" }
    let response = await alert.beginSheetModal(for: window)
    if response == .alertFirstButtonReturn { return .password(field.stringValue) }
    guard response == .alertSecondButtonReturn else { throw CancellationError() }
    let panel = NSOpenPanel()
    panel.directoryURL = .homeDirectory.appending(path: ".ssh")
    panel.showsHiddenFiles = true
    panel.prompt = "使用一次"
    guard await panel.beginSheetModal(for: window) == .OK, let url = panel.url else {
      throw CancellationError()
    }
    let result = try await runtime.call(
      "credential_read_private_key_file", ["path": .string(url.path)])
    return .key(result["content"].text, passphrase: field.stringValue)
  }
}
