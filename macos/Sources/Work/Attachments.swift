import QuickLook
import SwiftUI

struct UploadReceipt {
  let urls: [URL]
  let plan: Bool
  var completed = 0
  var latest = ""
  var failure: String?
  var compose = [String]()
  var directory = ""
  var reference = ""
}

extension Workspace {
  func upload(_ urls: [URL], server: Server, row: ExtremeWorkspace, destination: String)
    async throws -> [String]
  {
    guard permission != "readonly", server.id == row.serverId, !urls.isEmpty,
      destination.hasPrefix("BLS-"), !destination.contains("/")
    else { throw WorkError("当前任务不允许上传。") }
    try await UploadCheck.validate(urls)
    let session = try await connect(server)
    guard uploadProgress[session] == nil else { throw WorkError("同一台服务器正在上传文件，完成后可重试。") }
    uploadProgress[session] = (row.id, 0)
    defer { uploadProgress[session] = nil }
    let home = try await runtime.call(
      "sftp_realpath", ["sessionId": .string(session), "path": "."])
    guard home.text.hasPrefix("/"), session == sessions[server.id], permission != "readonly" else {
      throw WorkError("无法确认目标目录或权限。")
    }
    let path = try await runtime.call(
      "sftp_mkdir", ["sessionId": .string(session), "path": .string(home.text + "/" + destination)])
    uploads[row.id]?.directory = path.text
    guard path.text.hasSuffix("/" + destination), session == sessions[server.id],
      permission != "readonly"
    else { throw WorkError("上传目录、连接或权限已更改。") }
    let files = try await runtime.call(
      "sftp_upload",
      [
        "sessionId": .string(session), "localPaths": .array(urls.map { .string($0.path) }),
        "remoteDir": path,
      ]
    ).list
    let compose = files.map { $0["path"].text }.filter {
      $0.hasPrefix(path.text + "/") && ComposeReview.matches($0)
    }
    let reference =
      "已上传至服务器 " + path.text + "（\(files.count) 个文件）："
      + urls.map(\.lastPathComponent).joined(separator: "、")
    uploads[row.id]?.completed = files.count
    uploads[row.id]?.reference = reference
    uploads[row.id]?.compose = compose
    edit(row.id) { $0.draft += ($0.draft.isEmpty ? "" : "\n") + reference + "\n" }
    return compose
  }
}

struct AttachmentShelf: View {
  let store: Workspace
  let row: ExtremeWorkspace
  @State var preview: URL?
  var body: some View {
    if let media = store.media[row.id], !media.isEmpty {
      ScrollView(.horizontal, showsIndicators: false) {
        HStack(spacing: 6) {
          ForEach(media) { part in
            AntigravityMediaChip(
              part: part,
              onPreview: { preview = part.local },
              onRemove: { store.media[row.id]?.removeAll { $0.id == part.id } }
            )
          }
        }
      }.fixedSize(horizontal: false, vertical: true).quickLookPreview($preview)
    }
    if let receipt = store.uploads[row.id] {
      HStack(spacing: 8) {
        if store.uploading.contains(row.id) {
          ProgressView().controlSize(.small)
          Text("已上传 \(receipt.completed) 个文件 · " + receipt.latest)
            .font(.caption)
            .lineLimit(1)
            .truncationMode(.middle)
        } else {
          if let error = receipt.failure {
            Label(error, systemImage: "exclamationmark.triangle")
              .font(.caption)
              .foregroundStyle(.orange)
              .lineLimit(2)
              .help(error)
            Button("重试") { store.confirmUpload(receipt.urls, row: row, plan: receipt.plan) }
              .controlSize(.small)
          } else {
            Menu {
              Button("复制远程目录") {
                copyText(receipt.directory)
                store.showFeedback("已复制目录")
              }
              Button("再次引用路径") { store.appendDraft(receipt.reference) }
              ForEach(receipt.urls, id: \.self) { url in
                Button("在 Finder 中显示 " + url.lastPathComponent) {
                  NSWorkspace.shared.activateFileViewerSelecting([url])
                }
              }
            } label: {
              HStack(spacing: 5) {
                Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
                Text("已上传 \(receipt.completed) 个文件")
                Text(receipt.directory)
                  .font(.caption2.monospaced())
                  .foregroundStyle(.secondary)
                  .lineLimit(1)
                  .truncationMode(.middle)
                Image(systemName: "chevron.down")
                  .font(.system(size: 9, weight: .semibold))
                  .foregroundStyle(.secondary)
              }
              .font(.caption)
              .padding(.horizontal, 4)
              .padding(.vertical, 2)
            }
            .menuStyle(.button)
            .buttonStyle(
              WorkHoverCardButtonStyle(
                cornerRadius: 5, fillOpacity: 0, hoverFillOpacity: 0.06, borderOpacity: 0,
                hoverBorderOpacity: 0))
            .menuIndicator(.hidden)
            .fixedSize()
            .help(receipt.directory)
            if !receipt.compose.isEmpty {
              Menu {
                ForEach(receipt.compose, id: \.self) { path in
                  Button(path) { store.prepareCompose(path) }
                }
              } label: {
                HStack(spacing: 4) {
                  Text("部署计划")
                  Image(systemName: "chevron.down")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(.secondary)
                }
                .font(.caption)
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
              }
              .menuStyle(.button)
              .buttonStyle(
                WorkHoverCardButtonStyle(
                  cornerRadius: 5, fillOpacity: 0.05, hoverFillOpacity: 0.09, borderOpacity: 0,
                  hoverBorderOpacity: 0.14))
              .menuIndicator(.hidden)
              .fixedSize()
              .disabled(row.current?.active == true)
            }
          }
          Spacer()
          Button("移除引用", systemImage: "xmark") {
            if !receipt.reference.isEmpty {
              store.edit(row.id) {
                $0.draft = $0.draft.replacingOccurrences(of: receipt.reference + "\n", with: "")
              }
            }
            store.uploads[row.id] = nil
          }
          .help("移除引用，保留已上传的文件")
          .labelStyle(.iconOnly)
          .buttonStyle(WorkHoverIconButtonStyle(width: 18, height: 18, cornerRadius: 9))
          .font(.system(size: 10, weight: .semibold))
          .foregroundStyle(.secondary)
        }
      }
      .padding(.horizontal, 8)
      .padding(.vertical, 5)
      .background(RoundedRectangle(cornerRadius: 8).fill(Color.primary.opacity(0.04)))
      .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.primary.opacity(0.10), lineWidth: 1))
    }
  }
}
