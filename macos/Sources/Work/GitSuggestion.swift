import Foundation

/// Only suggest non-secret fields. Credentials always come from the secure
/// settings form and the normal Rust validator.
struct GitSuggestion: Equatable, Identifiable {
  let id = UUID()
  let owner: String
  let serverID: String
  let repository: String
  let useSSH: Bool
  let keyPath: String

  static func requested(_ raw: String) -> Bool {
    let text = raw.replacingOccurrences(
      of: #"[，,；;]\s*(?:不要|不用|禁止|别)(?:允许|开启|启用)?(?:推送|push)[。！! ]*$"#, with: "",
      options: [.regularExpression, .caseInsensitive])
    return !text.workMatches(
      #"不要|别再?|不用|不想|取消|怎么|如何|为什么|解释|示例|教程|do not|don't|how to|(?:添加到|上传到|配置到|加入到?)\s*(?:github|gitlab|gitee)\s*(?:的)?(?:账户|账号|仓库|设置)"#
    )
      && text.workMatches(#"添加|加入|存到|保存|录入|导入|绑定|配置|新增|登记|add\b|save\b|register\b"#)
      && text.workMatches("git")
      && text.workMatches(#"密钥|秘钥|私钥|公钥|令牌|授权|凭据|ssh|\bkeys?\b|credentials?|tokens?"#)
      && text.workMatches(#"设置|本机|客户端|settings|\bwork\b"#)
  }

  static func normalize(_ raw: String, ssh: Bool) -> String? {
    let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    guard
      let m = text.workCapture(#"^(https://|git@)([a-z0-9.-]+)(:\d+)?([/:])([a-z0-9_.~/+-]+)/?$"#)
    else { return nil }
    let web = m[1].lowercased() == "https://"
    guard web ? m[4] == "/" : (m[4] == ":" && m[3].isEmpty) else { return nil }
    let port = m[3] == ":443" ? "" : m[3]
    var path = m[5]
    if path.hasSuffix("/") { path.removeLast() }
    let parts = path.components(separatedBy: "/")
    guard parts.count >= 2, !parts.contains(where: { ["", ".", ".."].contains($0) }),
      !ssh || port.isEmpty
    else { return nil }
    if !path.lowercased().hasSuffix(".git") { path += ".git" }
    return (ssh ? "git@" + m[2] + ":" : "https://" + m[2].lowercased() + port + "/") + path
  }

  init(owner: String, serverID: String, input: String, previous: String) {
    self.owner = owner
    self.serverID = serverID
    let reply = input.workMatches("这个|该|这把|刚才|上面|当前|上述|它|这份|this|above|that") ? previous : ""
    func matches(_ text: String, _ pattern: String) -> [String] {
      guard let regex = try? NSRegularExpression(pattern: pattern, options: .caseInsensitive) else {
        return []
      }
      return regex.matches(in: text, range: NSRange(text.startIndex..., in: text)).compactMap {
        guard let range = Range($0.range, in: text) else { return nil }
        return String(text[range])
      }
    }
    func paths(_ text: String) -> [String] {
      matches(text, #"/(?:[\w.-]+/)+\.ssh/[\w.-]+(?=$|[\s，。；、)\x60])"#).filter {
        !$0.workMatches(#"(?:\.pub|/(?:authorized_keys|known_hosts|config))$|/\.\./"#)
      }
    }
    func repos(_ text: String, fromReply: Bool) -> [String] {
      matches(
        text,
        #"(?:https://[a-z\d.-]+(?::\d+)?/|git@[a-z\d.-]+:)[\w.-]+(?:/[\w.-]+)+/?(?=$|[\s，。；、)\x60])"#
      ).filter {
        if $0.hasPrefix("git@") || $0.workMatches(#"\.git/?$"#) { return true }
        if $0.workMatches(#"^https://(?:github\.com|gitee\.com|bitbucket\.org)/"#) {
          return $0.workMatches(#"^https://[^/]+/[^/]+/[^/]+/?$"#)
        }
        return !fromReply || $0.workMatches(#"^https://(?:gitlab\.com|git\.|gitlab\.)"#)
      }
    }
    let own = repos(input, fromReply: false)
    let candidates = own.isEmpty ? repos(reply, fromReply: true) : own
    let given = paths(input)
    let keys = Set(given.isEmpty ? paths(reply) : given)
    let ssh =
      !input.workMatches(#"\bhttps\b(?!://)|令牌|\btoken\b"#)
      && (input.workMatches("ssh|私钥|公钥") || !keys.isEmpty
        || candidates.contains { $0.hasPrefix("git@") })
    let urls = Set(candidates.map { Self.normalize($0, ssh: ssh) ?? "" })
    useSSH = ssh
    keyPath = ssh && keys.count == 1 ? keys.first ?? "" : ""
    repository = urls.count == 1 ? urls.first ?? "" : ""
  }

  static func draft(
    server: String, repository: String, ssh: Bool, path: String, name: String, token: String
  ) -> JSON {
    .object([
      "repository": .string(normalize(repository, ssh: ssh) ?? repository),
      "serverId": .string(server), "username": .string(ssh ? "git" : name),
      "sshKeyPath": ssh ? .string(path) : .null, "token": .string(ssh ? "" : token),
      "allowPush": false,
    ])
  }
}
