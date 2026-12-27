import CryptoKit
import SwiftUI
import UniformTypeIdentifiers

struct ReleasePackage: Sendable {
  let id, name: String
  let file: URL

  // Local drafts survive a restart without retaining a path outside the data directory.
  static func location(_ root: URL, owner: String, id: String) throws -> URL {
    guard owner.workMatches(#"\A[A-Za-z0-9_-]+\z"#), id.hasPrefix("att-"),
      UUID(uuidString: String(id.dropFirst(4))) != nil
    else { throw WorkError("暂存路径无效，请重新选择文件。") }
    return root.appending(path: "automation/\(owner)/\(id)/release.zip")
  }
  static func prepare(at root: URL, owner: String, file: URL?, html: String?) throws -> Self {
    let id = "att-" + UUID().uuidString
    let destination = try location(root, owner: owner, id: id)
    let dir = destination.deletingLastPathComponent()
    let fm = FileManager.default
    try fm.createDirectory(
      at: dir, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    do {
      if let html {
        guard html.utf8.count <= 8_388_608, html.workMatches(#"<(?:html|body)\b"#) else {
          throw WorkError("请输入包含 html 或 body 标签且不超过 8 MB 的页面。")
        }
        try Data(html.utf8).write(to: dir.appending(path: "index.html"), options: .atomic)
        defer { try? fm.removeItem(at: dir.appending(path: "index.html")) }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/zip")
        process.currentDirectoryURL = dir
        process.arguments = ["-0", "-q", "release.zip", "index.html"]
        process.environment = ["PATH": "/usr/bin:/bin"]
        try process.run()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else { throw WorkError("无法创建 HTML 单页部署包。") }
      } else {
        guard let file, file.isFileURL, file.pathExtension.lowercased() == "zip" else {
          throw WorkError("请选择 ZIP 部署包。")
        }
        let values = try file.resourceValues(forKeys: [
          .fileSizeKey, .isRegularFileKey, .isSymbolicLinkKey,
        ])
        guard values.isRegularFile == true, values.isSymbolicLink != true,
          let size = values.fileSize, (1...1_073_741_824).contains(size)
        else {
          throw WorkError("请选择不超过 1 GiB 的非空 ZIP 文件。")
        }
        try fm.copyItem(at: file, to: destination)
      }
      let handle = try FileHandle(forReadingFrom: destination)
      defer { try? handle.close() }
      guard try handle.read(upToCount: 4) == Data([80, 75, 3, 4]) else {
        throw WorkError("ZIP 文件格式无效。")
      }
      return Self(id: id, name: file?.lastPathComponent ?? "index.html.zip", file: destination)
    } catch {
      try? fm.removeItem(at: dir)
      throw error
    }
  }

  func stage(
    runtime: OpsRuntime, session: String, owner: String,
    progress: @MainActor @Sendable (Int) -> Void
  ) async throws -> (String, String) {
    guard owner.workMatches(#"\A[A-Za-z0-9_-]+\z"#), id.workMatches(#"\Aatt-[a-zA-Z0-9-]+\z"#)
    else {
      throw WorkError("无法验证暂存目录。")
    }
    let input = try FileHandle(forReadingFrom: file)
    defer { try? input.close() }
    let total = try input.seekToEnd()
    guard total > 0, total <= 1_073_741_824 else { throw WorkError("部署包为空或超过 1 GiB。") }
    try input.seek(toOffset: 0)
    func execute(_ command: String) async throws -> String {
      let reply = try await runtime.call(
        "ssh_exec",
        ["sessionId": .string(session), "command": .string(command), "timeoutMs": 60000])
      guard reply["exit_code"] == 0, !reply["truncated"].flag else {
        throw WorkError("暂存目录或校验命令执行失败，请检查服务器权限及 SHA-256 工具。")
      }
      return reply["stdout"].text.trimmingCharacters(in: .whitespacesAndNewlines)
    }
    let parent = ".bls-ops/staging/\(owner)/\(id)"
    let path = try await execute(
      "umask 077 && cd \"$HOME\" && mkdir -p -- \(parent) && cd -- \(parent) && pwd -P")
    guard path.hasPrefix("/"), path.hasSuffix("/" + parent), !path.contains("\n") else {
      throw WorkError("暂存目录不匹配，已停止上传。")
    }
    let target = path + "/" + UUID().uuidString + ".zip"
    let part = target + ".part"
    var checksum = SHA256()
    var count: Int64 = 0
    while let data = try input.read(upToCount: 256 * 1024), !data.isEmpty {
      try Task.checkCancellation()
      let written = try await runtime.call(
        "sftp_write_chunk",
        [
          "sessionId": .string(session), "path": .string(part),
          "offset": .int(count), "contentBase64": .string(data.base64EncodedString()),
        ])
      count += Int64(data.count)
      guard written == .int(count), count <= total else { throw WorkError("上传字节数不匹配，请重新选择部署包。") }
      checksum.update(data: data)
      await progress(min(99, Int(count * 100 / Int64(total))))
    }
    guard count == total else { throw WorkError("上传未完成，请重试。") }
    try await runtime.call(
      "sftp_stage_finish",
      ["sessionId": .string(session), "partPath": .string(part), "target": .string(target)])
    let digest = checksum.finalize().map { String(format: "%02x", $0) }.joined()
    let remote = try await execute(
      "if command -v sha256sum >/dev/null; then sha256sum; else shasum -a 256; fi < "
        + ComposeReview.quote(target))
    guard remote.split(whereSeparator: \.isWhitespace).first == Substring(digest) else {
      throw WorkError("暂存文件 SHA-256 不符，请重新上传。")
    }
    await progress(100)
    return (target, digest)
  }
}

struct ReleaseFields: View {
  @Binding var source: String
  @Binding var repo: String
  @Binding var branch: String
  @Binding var file: URL?
  @Binding var html: String
  let previousName: String
  var body: some View {
    Picker("发布来源", selection: $source) {
      Text("Git 仓库").tag("git")
      Text("ZIP 部署包").tag("file")
      Text("HTML 单页").tag("html")
    }
    if source == "git" {
      WorkFormField("仓库地址", text: $repo)
      WorkFormField("分支或标签", text: $branch)
    } else if source == "html" {
      WorkFormTextArea("index.html", text: $html, lines: 3...6)
      if html.isEmpty {
        Button("使用测试页") {
          html =
            "<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>Work</title></head>\n<body><h1>Work · 自动化发布测试</h1></body></html>"
        }
      }
      Text("仅包含 index.html，发布会替换整个目录。请使用独立的测试站点。").foregroundStyle(.orange)
    } else {
      LabeledContent("ZIP 部署包") {
        Text(file?.lastPathComponent ?? previousName).lineLimit(1).truncationMode(.middle)
        Button("选择文件…") {
          let panel = NSOpenPanel()
          panel.allowsMultipleSelection = false
          panel.allowedContentTypes = [.zip]
          guard let window = NSApp.keyWindow else { return }
          panel.beginSheetModal(for: window) { response in
            if response == .OK { file = panel.url }
          }
        }
      }
    }
  }
}
