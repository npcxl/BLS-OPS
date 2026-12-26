import SwiftUI
import UniformTypeIdentifiers

struct Composer: View {
  @Bindable var store: Workspace
  let row: ExtremeWorkspace
  @State var dragging = false
  @State var usage = false
  var active: Bool { row.current?.active == true }
  var queue: Bool {
    store.shouldQueue(row, option: false, hasMedia: store.media[row.id]?.isEmpty == false)
  }
  var disconnected: Bool { !row.isDemo && row.database == nil && store.session == nil }
  var busy: Bool { store.loading.contains(row.id) || store.uploading.contains(row.id) }
  var empty: Bool { row.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
  var sendLabel: String { active ? (queue ? "完成后发送" : "补充给当前任务") : "发送" }
  var body: some View {
    VStack(spacing: 8) {
      if disconnected {
        HStack {
          Label(store.server == nil ? "服务器已删除" : "服务器未连接", systemImage: "bolt.slash")
            .foregroundStyle(.secondary)
          Spacer()
          if let server = store.server {
            Button(store.connecting.contains(server.id) ? "连接中…" : "重新连接") {
              guard store.connecting.insert(server.id).inserted else { return }
              store.perform {
                defer { store.connecting.remove(server.id) }
                _ = try await store.connect(server)
              }
            }.disabled(store.connecting.contains(server.id))
          }
        }.controlSize(.small)
      }
      if let items = store.media[row.id], !items.isEmpty {
        ScrollView(.horizontal, showsIndicators: false) {
          HStack {
            ForEach(items) { part in
              Button(part.name, systemImage: "xmark.circle") {
                store.media[row.id]?.removeAll { $0.id == part.id }
              }.help("移除附件")
            }
          }
        }.fixedSize(horizontal: false, vertical: true)
      }
      if store.uploading.contains(row.id) {
        HStack {
          ProgressView().controlSize(.small)
          Text("正在上传到服务器…")
          Spacer()
        }
      }
      ZStack(alignment: .topLeading) {
        if row.draft.isEmpty {
          Text(
            store.pending
              ? "可以继续输入，当前任务完成后发送…"
              : active
                ? (queue ? "排队发送下一条消息…" : "补充给当前任务…")
                : row.isDemo ? "输入消息体验本地演示…" : "描述要做什么，或把文件拖到这里"
          )
          .foregroundStyle(.tertiary).padding(.leading, 5).allowsHitTesting(false)
        }
        MessageInput(
          text: $store.draft, store: store,
          servers: row.isDemo ? ["演示服务器"] : store.servers.map(\.name)
        ) {
          guard !disconnected else { return }
          store.submit(
            alternate: NSApp.currentEvent?.modifierFlags.contains(.option) == true
              && !store.pending)
        }.frame(height: store.pending ? 37 : 66).disabled(busy)
      }
      HStack(spacing: 7) {
        if !row.isDemo {
          Menu {
            if row.database == nil {
              Button("上传文件到服务器…", systemImage: "arrow.up.doc") { store.pickUpload(folder: false) }
              Button("上传本机文件夹…", systemImage: "folder") { store.pickUpload(folder: true) }
              Button("向模型发送图片或视频…", systemImage: "photo") { store.pickMedia() }
              Divider()
              Button("远程文件") { store.inspect(.files) }
            }
            Button("引用数据库查询") { store.inspect(.database) }
            Button("MCP 工具 · \(store.enabledTools.count) 已启用") { store.page = .mcp }
          } label: {
            Image(systemName: "plus.circle")
          }.menuStyle(.borderlessButton).menuIndicator(.hidden).frame(width: 20).help("添加附件与工具")
            .disabled(busy)
          modelPicker
          Menu {
            Menu("上下文预算") {
              ForEach([0, 16384, 32768, 65536, 131072, 262144], id: \.self) { n in
                Button(((store.budget ?? 0) == n ? "✓  " : "") + (n == 0 ? "自动" : "\(n/1024)K")) {
                  store.budget = n == 0 ? nil : n
                  store.saveChoice()
                }
              }
            }
            Divider()
            ForEach(["auto", "low", "medium", "high", "max"], id: \.self) { key in
              Button((store.effort == key ? "✓  " : "") + effortLabel(key)) {
                store.effort = key
                store.saveChoice()
              }
            }
          } label: {
            Image(systemName: store.effort == "max" ? "list.bullet.clipboard.fill" : "brain")
          }.menuStyle(.borderlessButton).menuIndicator(.hidden).frame(width: 21).help(
            "思考强度 · " + effortLabel(store.effort))
          if row.database != nil {
            Label("只读", systemImage: "lock.shield")
          } else {
            Menu {
              Button("只读") { store.permission = "readonly" }
              Button("按需确认") { store.permission = "ask" }
              Button("完全访问") { store.permission = "full" }
            } label: {
              Label(
                store.permission == "ask" ? "按需确认" : store.permission == "full" ? "完全访问" : "只读",
                systemImage: store.permission == "full" ? "lock.open" : "lock.shield")
            }.fixedSize()
          }
        } else {
          Label("本地演示", systemImage: "desktopcomputer").foregroundStyle(.secondary)
        }
        Spacer(minLength: 1)
        if let context = store.snapshot?.context ?? row.current?.usage {
          Button {
            usage.toggle()
          } label: {
            let ratio =
              (Double(context["used"].text) ?? 0) / max(1, Double(context["budget"].text) ?? 1)
            ZStack {
              Circle().stroke(.tertiary, lineWidth: 2.5)
              Circle().trim(from: 0, to: min(1, ratio)).stroke(Color.accentColor, lineWidth: 2.5)
                .rotationEffect(.degrees(-90))
            }.frame(width: 14, height: 14)
          }.buttonStyle(.plain).help("上下文用量").popover(isPresented: $usage) {
            UsageDetails(context: context).padding(16).frame(width: 240)
          }
        }
        if active {
          if !store.pending && row.database == nil {
            Menu {
              Button("补充给当前任务") { store.edit(row.id) { $0.queueWhileBusy = false } }
              Button("完成后发送") { store.edit(row.id) { $0.queueWhileBusy = true } }
            } label: {
              Image(
                systemName: queue
                  ? "text.line.first.and.arrowtriangle.forward" : "arrow.turn.up.left")
            }.menuStyle(.borderlessButton).frame(width: 33).help(sendLabel + " · ⌥↩ 立即补充")
          }
          Button("停止", systemImage: "stop.fill") { store.decide("cancel") }.labelStyle(.iconOnly)
            .help("停止任务").disabled(store.deciding.contains(row.current?.id ?? ""))
        }
        if busy {
          ProgressView().controlSize(.small)
        } else {
          Button(sendLabel, systemImage: active && queue ? "text.badge.plus" : "arrow.up") {
            store.submit()
          }
          .buttonStyle(.borderedProminent).labelStyle(.iconOnly).buttonBorderShape(.circle)
          .controlSize(.regular).disabled(
            disconnected || (empty && store.media[row.id]?.isEmpty != false)
          ).help(
            sendLabel)
        }
      }.controlSize(.small)
    }.padding(12)
      .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 16))
      .overlay(
        RoundedRectangle(cornerRadius: 16).strokeBorder(
          dragging ? Color.accentColor : Color(nsColor: .separatorColor))
      )

      .dropDestination(for: URL.self) { urls, _ in
        guard !row.isDemo, row.database == nil, !busy, !urls.isEmpty, urls.allSatisfy(\.isFileURL)
        else { return false }
        store.confirmUpload(urls, row: row)
        return true
      } isTargeted: {
        dragging = $0
      }
      .padding(.horizontal, 18).padding(.top, 11).padding(.bottom, 16)
  }
  var modelPicker: some View {
    Menu {
      ForEach(store.providers.filter(\.enabled)) { provider in
        ForEach(
          provider.model_ids?.isEmpty == false ? provider.model_ids! : [provider.model], id: \.self
        ) { m in
          Button(provider.name + " · " + m) {
            store.provider = provider.id
            store.model = m
            store.saveChoice()
          }
        }
      }
      Divider()
      SettingsLink { Text("管理模型…") }
    } label: {
      Text(store.model.isEmpty ? "选择模型" : store.model).lineLimit(1).truncationMode(.middle)
    }
    .frame(minWidth: 48, idealWidth: 116, maxWidth: 172)
  }
  func effortLabel(_ k: String) -> String {
    ["auto": "自动", "low": "低", "medium": "中", "high": "高", "max": "MAX · 先制定计划"][k] ?? k
  }
}

struct MediaPart: Identifiable, Sendable {
  let id = UUID()
  let name: String
  let value: JSON
  static func load(_ urls: [URL]) async throws -> [MediaPart] {
    try await Task.detached {
      var remaining = 16 * 1024 * 1024
      return try urls.map { url in
        let info = try url.resourceValues(forKeys: [
          .fileSizeKey, .contentTypeKey, .isRegularFileKey,
        ])
        guard info.isRegularFile == true, let type = info.contentType,
          let mime = type.preferredMIMEType,
          type.conforms(to: .image) || type.conforms(to: .movie)
        else { throw WorkError("请选择图片或视频。") }
        guard let size = info.fileSize, size <= remaining else {
          throw WorkError("本轮媒体附件合计不能超过 16 MB。")
        }
        let data = try Data(contentsOf: url)
        remaining -= data.count
        guard remaining >= 0 else { throw WorkError("附件过大。") }
        let urlString = "data:" + mime + ";base64," + data.base64EncodedString()
        return MediaPart(
          name: url.lastPathComponent,
          value: .object([
            "type": type.conforms(to: .image) ? "image_url" : "video_url",
            "url": .string(urlString), "mimeType": .string(mime),
            "label": .string(url.lastPathComponent),
          ]))
      }
    }.value
  }
}

extension Workspace {
  func pickMedia() {
    guard let row = chat, !row.isDemo, let window = NSApp.keyWindow
    else { return }
    let panel = NSOpenPanel()
    panel.allowedContentTypes = [.image, .movie]
    panel.allowsMultipleSelection = true
    panel.message = "发送后，这些附件会随消息交给所选模型。仅在当前草稿保留，重新选择将替换。"
    panel.beginSheetModal(for: window) { result in
      guard result == .OK else { return }
      self.perform {
        self.loading.insert(row.id)
        defer {
          self.loading.remove(row.id)
          self.advance(row.id)
        }
        self.media[row.id] = try await MediaPart.load(panel.urls)
      }
    }
  }
  func pickUpload(folder: Bool) {
    guard let row = chat, !row.isDemo, let window = NSApp.keyWindow else { return }
    let panel = NSOpenPanel()
    panel.canChooseDirectories = folder
    panel.canChooseFiles = !folder
    panel.allowsMultipleSelection = true
    panel.beginSheetModal(for: window) { response in
      if response == .OK { self.confirmUpload(panel.urls, row: row) }
    }
  }
  func confirmUpload(_ urls: [URL], row: ExtremeWorkspace) {
    guard !row.isDemo, let server = servers.first(where: { $0.id == row.serverId }),
      let window = NSApp.keyWindow
    else { return }
    let alert = NSAlert()
    let destination = "BLS-" + UUID().uuidString.prefix(10)
    alert.messageText = "上传到 \(server.name) ？"
    alert.informativeText =
      "目标为 \(server.username)@\(server.host) 的新目录 ./\(destination)。文件夹将包含子目录和隐藏文件，请先检查敏感内容。\n\n"
      + urls.map(\.lastPathComponent).joined(separator: "\n")
    alert.addButton(withTitle: "取消")
    alert.addButton(withTitle: "上传到服务器")
    alert.beginSheetModal(for: window) { response in
      guard response == .alertSecondButtonReturn, self.uploading.insert(row.id).inserted else {
        return
      }
      self.perform {
        defer { self.uploading.remove(row.id) }
        try await UploadCheck.validate(urls)
        let session = try await self.connect(server)
        let home = try await self.runtime.call(
          "sftp_realpath", ["sessionId": .string(session), "path": "."])
        guard home.text.hasPrefix("/") else { throw WorkError("无法定位服务器主目录。") }
        let path = try await self.runtime.call(
          "sftp_mkdir",
          ["sessionId": .string(session), "path": .string(home.text + "/" + destination)])
        let files = try await self.runtime.call(
          "sftp_upload",
          [
            "sessionId": .string(session), "localPaths": .array(urls.map { .string($0.path) }),
            "remoteDir": path,
          ])
        let reference =
          "已上传至服务器 " + path.text + "（\(files.list.count) 个文件）："
          + urls.map(\.lastPathComponent).joined(separator: "、")
        self.edit(row.id) { $0.draft += ($0.draft.isEmpty ? "" : "\n") + reference + "\n" }
      }
    }
  }
}

// The SFTP directory walker follows links. Confirm only the files contained
// in the user's selection, and reject ambiguous root names before connecting.
enum UploadCheck {
  static func validate(_ urls: [URL]) async throws {
    try await Task.detached { try walk(urls) }.value
  }
  private static func walk(_ urls: [URL]) throws {
    guard Set(urls.map(\.lastPathComponent)).count == urls.count else {
      throw WorkError("所选项目中有重名文件，请分批上传。")
    }
    let keys: Set<URLResourceKey> = [.isDirectoryKey, .isRegularFileKey, .isSymbolicLinkKey]
    func validateFile(_ url: URL) throws -> Bool {
      try Task.checkCancellation()
      guard url.isFileURL else { throw WorkError("请选择本机文件。") }
      let info = try url.resourceValues(forKeys: keys)
      guard info.isSymbolicLink != true, info.isDirectory == true || info.isRegularFile == true
      else {
        throw WorkError("请移除符号链接或特殊文件后重试。未上传 " + url.path)
      }
      return info.isDirectory == true
    }
    for root in urls {
      guard try validateFile(root) else { continue }
      guard
        let iterator = FileManager.default.enumerator(
          at: root, includingPropertiesForKeys: Array(keys))
      else { throw WorkError("目录无法读取。") }
      for case let item as URL in iterator { _ = try validateFile(item) }
    }
  }
}
