import Foundation

// Registry entries are untrusted. Match registryToCatalog before offering a
// launch configuration. An entry never starts a process during search or fill.
struct McpLaunch: Equatable {
  var kind = "stdio"
  let command: String
  var arguments = [String]()
  static func candidate(_ entry: JSON, statuses: JSON) -> Self? {
    for remote in entry["remotes"].list {
      let value = remote["url"].text
      guard remote["type"] == "streamable-http", !remote["requiresConfiguration"].flag,
        !value.contains("{"), !value.contains("}"), let url = URL(string: value),
        url.scheme?.lowercased() == "https", url.host != nil, url.user == nil, url.password == nil
      else { continue }
      return Self(kind: "http", command: value)
    }
    let packages = entry["packages"].list.compactMap(package)
    return packages.first(where: { statuses[$0.command] == "ready" }) ?? packages.first
  }
  static func package(_ item: JSON) -> Self? {
    guard item["transport"] == "stdio", !item["requiresConfiguration"].flag else { return nil }
    let id = item["identifier"].text.trimmingCharacters(in: .whitespacesAndNewlines)
    let version = item["version"].text.trimmingCharacters(in: .whitespacesAndNewlines)
    func valid(_ value: String, _ pattern: String) -> Bool {
      value.range(of: pattern, options: [.regularExpression, .caseInsensitive]) != nil
    }
    guard version.isEmpty || valid(version, #"\A[a-z0-9][a-z0-9._+-]*\z"#) else { return nil }
    switch item["registryType"].text.lowercased() {
    case "npm" where valid(id, #"\A(?:@[a-z0-9][a-z0-9_.-]*/)?[a-z0-9][a-z0-9_.-]*\z"#):
      return Self(command: "npx", arguments: ["-y", version.isEmpty ? id : id + "@" + version])
    case "pypi" where valid(id, #"\A[a-z0-9][a-z0-9_.-]*\z"#):
      if id == "k8s-aiops" && version == "0.16.0" {
        return Self(command: "uvx", arguments: ["--from", "k8s-aiops==0.16.0", "k8s-aiops-mcp"])
      }
      return Self(command: "uvx", arguments: [version.isEmpty ? id : id + "==" + version])
    case "oci"
    where valid(
      id,
      #"\A[a-z0-9][a-z0-9._:-]*(?:/[a-z0-9][a-z0-9._-]*)*(?::[a-z0-9_.-]+)?(?:@sha256:[a-f0-9]{64})?\z"#
    ):
      let pinned = id.split(separator: "/").last?.contains(":") == true
      return Self(
        command: "docker",
        arguments: ["run", "-i", "--rm", pinned || version.isEmpty ? id : id + ":" + version])
    default: return nil
    }
  }
}
