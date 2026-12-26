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
  var welcome: Bool { row.id == "welcome" }
  var disconnected: Bool { !welcome && !row.isDemo && row.database == nil && store.session == nil }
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
          if store.providers.allSatisfy({ !$0.enabled }) {
            SettingsLink { Label("配置模型", systemImage: "cpu") }
          }
        }.controlSize(.small)
      }
      AttachmentShelf(store: store, row: row)
      ZStack(alignment: .topLeading) {
        if row.draft.isEmpty {
          Text(
            store.pending
              ? "可以继续输入，当前任务完成后发送…"
              : active
                ? (queue ? "排队发送下一条消息…" : "补充给当前任务…")
                : row.isDemo ? "输入消息体验本地演示…" : "描述要做什么，或把文件拖到这里"
          )
          .font(.system(size: 14)).foregroundStyle(.secondary).padding(.leading, 5).padding(.top, 2)
          .allowsHitTesting(false)
        }
        MessageInput(
          text: $store.draft, store: store,
          servers: row.isDemo ? ["演示服务器"] : store.servers.map(\.name),
          welcome: welcome || row.turns.isEmpty
        ) {
          guard !disconnected else { return }
          if welcome {
            store.creating = true
            return
          }
          store.submit(
            alternate: NSApp.currentEvent?.modifierFlags.contains(.option) == true
              && !store.pending)
        }.disabled(busy)
      }
      GeometryReader { proxy in
        toolbar(compact: proxy.size.width < 515)
      }.frame(height: 25)
    }.padding(12)
      .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 15))
      .overlay(
        RoundedRectangle(cornerRadius: 15).strokeBorder(
          dragging ? Color.accentColor : Color(nsColor: .separatorColor),
          lineWidth: store.inputFocused ? 1.6 : 1)
      )
      .shadow(color: .black.opacity(0.045), radius: 5, y: 2)
      .dropDestination(for: URL.self) { urls, _ in
        guard !welcome, !row.isDemo, row.database == nil, !busy, !urls.isEmpty,
          urls.allSatisfy(\.isFileURL)
        else { return false }
        store.confirmUpload(urls, row: row)
        return true
      } isTargeted: {
        dragging = $0
      }
      .padding(.horizontal, 18).padding(.top, 6).padding(.bottom, 14)
  }
  func toolbar(compact: Bool) -> some View {
    HStack(spacing: 10) {
      Menu {
        if welcome || row.isDemo {
          Button("新建任务", systemImage: "plus") { store.creating = true }
          Button(row.isDemo ? "重新演示" : "体验对话演示", systemImage: "play.circle") { store.startDemo() }
          Button("体验服务卡片", systemImage: "server.rack") { store.startServiceDemo() }
        } else if row.database == nil {
          Button("上传文件到服务器…", systemImage: "arrow.up.doc") { store.pickUpload(folder: false) }
          Button("上传本机文件夹…", systemImage: "folder") { store.pickUpload(folder: true) }
          Button("向模型发送图片或视频…", systemImage: "photo") { store.pickMedia() }
          Divider()
          Button("远程文件") { store.inspect(.files) }
        }
        if !welcome && !row.isDemo {
          Button("引用数据库查询", systemImage: "cylinder") { store.inspect(.database) }
        }
        Button("MCP 工具 · \(store.enabledTools.count) 已启用") { store.page = .mcp }
      } label: {
        Image(systemName: "plus").font(.system(size: 15))
      }.menuStyle(.borderlessButton).menuIndicator(.hidden).frame(width: 20).help("添加附件与工具")
        .disabled(busy)
      modelPicker(compact: compact)
      Button("任务工具", systemImage: "square.stack.3d.up") { store.taskTools = true }
        .labelStyle(.iconOnly).buttonStyle(.plain).help("任务工具")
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
      Spacer(minLength: 1)
      if store.pending {
        HStack(spacing: 3) {
          Image(systemName: "exclamationmark.triangle")
          if !compact { Text("等待确认").font(.caption) }
        }.foregroundStyle(.orange)
      }
      if row.database != nil {
        DatabasePermissions(store: store, row: row)
      } else {
        Menu {
          Button("只读") { store.permission = "readonly" }
          Button("按需确认") { store.permission = "ask" }
          Button("完全访问") { store.permission = "full" }
        } label: {
          HStack(spacing: 4) {
            Image(systemName: store.permission == "full" ? "lock.open" : "shield")
            if !compact {
              Text(store.permission == "ask" ? "按需确认" : store.permission == "full" ? "完全访问" : "只读")
                .font(.callout)
            }
            Image(systemName: "chevron.down").font(.system(size: 9))
          }
        }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().help("权限模式")
      }
      if let context = store.snapshot?.context ?? row.current?.usage {
        Button {
          usage.toggle()
        } label: {
          let ratio =
            (Double(context["used"].text) ?? 0) / max(1, Double(context["budget"].text) ?? 1)
          HStack(spacing: 5) {
            ZStack {
              Circle().stroke(.tertiary, lineWidth: 2.5)
              Circle().trim(from: 0, to: min(1, ratio)).stroke(Color.accentColor, lineWidth: 2.5)
                .rotationEffect(.degrees(-90))
            }.frame(width: 14, height: 14)
            if !compact {
              Text(ratio, format: .percent.precision(.fractionLength(0))).font(.caption)
            }
          }
        }.buttonStyle(.plain).help("上下文用量").popover(isPresented: $usage) {
          UsageDetails(context: context).padding(16).frame(width: 240)
        }
      }
      if active {
        if !store.pending && row.database == nil && row.current?.deployment != true {
          Menu {
            Button("补充给当前任务") { store.edit(row.id) { $0.queueWhileBusy = false } }
            Button("完成后发送") { store.edit(row.id) { $0.queueWhileBusy = true } }
          } label: {
            Image(
              systemName: queue
                ? "text.line.first.and.arrowtriangle.forward" : "arrow.turn.up.left")
          }.menuStyle(.borderlessButton).frame(width: 33).help(sendLabel + " · ⌥↩ 立即补充")
        }
        Button("停止", systemImage: "stop.circle.fill") { store.decide("cancel") }.labelStyle(
          .iconOnly
        ).font(.system(size: 23)).buttonStyle(.plain)
          .help("停止任务").disabled(store.deciding.contains(row.current?.id ?? ""))
      }
      if busy {
        ProgressView().controlSize(.small)
      } else if !active || !empty || store.media[row.id]?.isEmpty == false {
        Button(
          sendLabel, systemImage: active && queue ? "plus.circle.fill" : "arrow.up.circle.fill"
        ) {
          if welcome { store.creating = true } else { store.submit() }
        }.font(.system(size: 23)).buttonStyle(.plain).labelStyle(.iconOnly)
          .disabled(disconnected || (empty && store.media[row.id]?.isEmpty != false)).help(
            sendLabel)
      }
    }.controlSize(.small)
  }
  func modelPicker(compact: Bool) -> some View {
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
      HStack(spacing: 4) {
        Image(systemName: "cpu")
        Text(row.isDemo ? "本地演示" : store.model.isEmpty ? "选择模型" : store.model)
          .lineLimit(1).truncationMode(.middle).frame(maxWidth: compact ? 68 : 144)
        Image(systemName: "chevron.down").font(.system(size: 9))
      }
    }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().help("切换模型")
  }
  func effortLabel(_ k: String) -> String {
    ["auto": "自动", "low": "低", "medium": "中", "high": "高", "max": "MAX · 先制定计划"][k] ?? k
  }
}

struct MediaPart: Identifiable, Sendable {
  let id = UUID()
  let name: String
  var local: URL? = nil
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
          local: url,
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
  func pickUpload(folder: Bool, plan: Bool = false) {
    guard let row = chat, !row.isDemo, let window = NSApp.keyWindow else { return }
    let panel = NSOpenPanel()
    if plan { panel.message = "选择包含 Compose 文件的项目。上传后先审阅部署计划。" }
    panel.canChooseDirectories = folder
    panel.canChooseFiles = !folder
    panel.allowsMultipleSelection = true
    panel.beginSheetModal(for: window) { response in
      if response == .OK { self.confirmUpload(panel.urls, row: row, plan: plan) }
    }
  }
  func confirmUpload(_ urls: [URL], row: ExtremeWorkspace, plan: Bool = false) {
    guard permission != "readonly" else {
      error = "只读模式无法上传文件。"
      return
    }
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
      self.uploads[row.id] = UploadReceipt(urls: urls, plan: plan)
      Task {
        defer {
          self.uploading.remove(row.id)
          self.advance(row.id)
        }
        do {
          let paths = try await self.upload(
            urls, server: server, row: row, destination: destination)
          if plan && self.selected == row.id {
            self.uploading.remove(row.id)
            if paths.count == 1 {
              self.prepareCompose(paths[0])
            } else if paths.isEmpty {
              self.error = "上传完成，但没有找到 Compose 文件。请补充 compose.yaml 或 docker-compose.yml。"
            }
          }
        } catch { self.uploads[row.id]?.failure = error.localizedDescription }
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
