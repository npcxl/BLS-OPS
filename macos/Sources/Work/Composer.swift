import SwiftUI
import UniformTypeIdentifiers

struct Composer: View {
  @Bindable var store: Workspace
  let row: ExtremeWorkspace
  let metrics: WorkChatMetrics
  @State private var blockedDraft: String?
  @AppStorage("work.sendWithCommand") private var sendWithCommand = false
  @State var usage = false
  @State private var choosingModel = false
  @State private var configure: ProviderPreset?
  @State private var sendLaunching = false
  @State private var hoveringSend = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  var active: Bool { row.current?.active == true }
  var queue: Bool {
    store.shouldQueue(row, option: false, hasMedia: store.media[row.id]?.isEmpty == false)
  }
  var welcome: Bool { row.id == "welcome" }
  var disconnected: Bool { !welcome && row.database == nil && store.session == nil }
  var busy: Bool { store.loading.contains(row.id) || store.uploading.contains(row.id) }
  var empty: Bool {
    row.context.references.isEmpty
      && row.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
  }
  var sendLabel: String { active ? (queue ? "完成后发送" : "补充给当前任务") : "发送" }
  var reconnecting: Bool { !welcome && store.connecting.contains(row.serverId) }
  var hasEnabledModel: Bool { store.providers.contains(where: \.enabled) }
  var hasContent: Bool { !empty || store.media[row.id]?.isEmpty == false }
  var blockedReason: String {
    if welcome { return "未连接服务器：请先选择或添加一台服务器后再发送。" }
    if disconnected { return "服务器未连接：请先重新连接服务器后再发送。" }
    return "尚未配置可用模型：请先启用或添加一个 AI 模型。"
  }
  func send(alternate: Bool = false) {
    // AppKit can deliver Return in the same run loop as insertText.
    // The rendered row may still contain the previous draft at that point.
    let current = store.chat
    guard welcome ? current == nil : current?.id == row.id, !busy, !reconnecting else { return }
    guard
      !store.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        || current?.context.references.isEmpty == false || store.media[row.id]?.isEmpty == false
    else { return }
    if welcome || disconnected || !hasEnabledModel {
      blockedDraft = store.draft
      return
    }
    store.submit(alternate: current?.current?.active == true && alternate && !store.pending)
  }
  private func triggerSendLaunch() {
    guard !reduceMotion else { return }
    withAnimation(.spring(response: 0.24, dampingFraction: 0.72)) {
      sendLaunching = true
    }
    Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(240))
      withAnimation(.spring(response: 0.28, dampingFraction: 0.8)) {
        sendLaunching = false
      }
    }
  }
  var body: some View {
    VStack(alignment: .leading, spacing: WorkChatMetrics.toolGap) {
      if blockedDraft == row.draft && (welcome || disconnected || !hasEnabledModel) && !reconnecting {
        HStack(spacing: 8) {
          Text(blockedReason).font(.callout).foregroundStyle(.secondary)
          Spacer(minLength: 4)
          if disconnected, let server = store.server {
            Button("重新连接") { store.perform { _ = try await store.connect(server) } }
              .controlSize(.small)
          } else if !welcome && !hasEnabledModel {
            Button("选择模型") { choosingModel = true }
              .controlSize(.small)
          }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      AttachmentShelf(store: store, row: row)
      if !row.context.references.isEmpty { ReferenceStrip(store: store, row: row) }
      ZStack(alignment: .topLeading) {
        if row.draft.isEmpty && !store.inputFocused {
          Text(
            row.database != nil
              ? "描述数据库运维需求…"
              : store.connecting.contains(row.serverId)
                ? "连接恢复后即可输入，草稿已保留"
                : (store.pending && active)
                  ? "当前正在等待你处理上方卡片 · 此处输入将自动排队"
                  : "描述要做什么，或把文件拖到这里（输入 @ 引用、/ 命令）"
          )
          .font(.body).foregroundStyle(Color(nsColor: .placeholderTextColor)).padding(.top, 2)
          .accessibilityHidden(true)
          .allowsHitTesting(false)
        }
        MessageInput(
          text: $store.draft, store: store,
          welcome: metrics.welcome, maxRows: metrics.maxRows
        ) {
          send(alternate: NSApp.currentEvent?.modifierFlags.contains(.option) == true)
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .disabled(busy || reconnecting)
        .help(sendWithCommand ? "⌘↩ 发送，↩ 换行" : "↩ 发送，⇧↩ 换行")
      }
      GeometryReader { proxy in
        toolbar(compact: proxy.size.width < 555)
      }.frame(height: WorkChatMetrics.toolbar)
    }
    .padding(.horizontal, WorkChatMetrics.editorInset + 6)
    .padding(.vertical, WorkChatMetrics.editorInset + 2)
    .background {
      RoundedRectangle(cornerRadius: 16)
        .fill(Color(nsColor: WorkChatColor.bubbleFill))
        .shadow(color: Color.black.opacity(0.055), radius: 8, y: 2)
        .contentShape(RoundedRectangle(cornerRadius: 16))
        .onTapGesture {
          guard !busy, !reconnecting, let field = store.messageEditor, !field.hasMarkedText()
          else { return }
          field.window?.makeFirstResponder(field)
        }
    }
    .overlay(
      RoundedRectangle(cornerRadius: 16)
        .stroke(
          store.inputFocused ? Color.accentColor.opacity(0.42) : Color.primary.opacity(0.11),
          lineWidth: 1)
    )
    .onChange(of: store.session) { blockedDraft = nil }
    .onChange(of: row.draft) { if row.draft != blockedDraft { blockedDraft = nil } }
    .dropDestination(for: URL.self) { urls, _ in
      guard !welcome, row.database == nil, !busy, !urls.isEmpty,
        urls.allSatisfy(\.isFileURL)
      else { return false }
      store.confirmUpload(urls, row: row)
      return true
    }
    .padding(.bottom, metrics.bottom)
  }
  func toolbar(compact: Bool) -> some View {
    HStack(spacing: compact ? 4 : 6) {
      Menu {
        if welcome {
          Button("新建任务", systemImage: "plus") { store.creating = true }
        } else if row.database == nil {
          Button("上传文件到服务器…", systemImage: "arrow.up.doc") { store.pickUpload(folder: false) }
          Button("上传本机文件夹…", systemImage: "folder") { store.pickUpload(folder: true) }
          Button("向模型发送图片或视频…", systemImage: "photo") { store.pickMedia() }
          Divider()
          Button("远程文件") { store.inspect(.files) }
        }
        if !welcome {
          Button("引用数据库查询", systemImage: "cylinder") { store.inspect(.database) }
        }
        Button("MCP 工具 · \(store.enabledTools.count) 已启用") {
          store.openSettings(.mcpConnections)
        }
      } label: {
        Image(systemName: "plus")
          .font(.system(size: 13, weight: .medium))
          .foregroundStyle(.secondary)
      }
      .menuStyle(.button)
      .buttonStyle(WorkHoverIconButtonStyle())
      .menuIndicator(.hidden)
      .fixedSize()
      .help("添加附件与工具")
      .accessibilityLabel("添加附件与工具")
      .disabled(busy)
      if row.database != nil {
        DatabasePermissions(store: store, row: row)
      } else {
        Menu {
          Picker("权限模式", selection: $store.permission) {
            Text("只读").tag("readonly")
            Text("按需确认").tag("ask")
            Text("完全访问").tag("full")
          }.pickerStyle(.inline)
          Divider()
          Button("管理权限", systemImage: "lock") { store.openSettings(.permissions) }
        } label: {
          HStack(spacing: 4) {
            Image(systemName: store.permission == "full" ? "lock.open" : "shield")
              .font(.system(size: 12))
              .foregroundStyle(store.permission == "full" ? Color.orange : Color.secondary)
            if !compact {
              Text(store.permission == "ask" ? "按需确认" : store.permission == "full" ? "完全访问" : "只读")
                .font(.callout)
            }
            Image(systemName: "chevron.down")
              .font(.system(size: 9, weight: .semibold))
              .foregroundStyle(.secondary)
          }
          .padding(.horizontal, 7)
          .frame(height: 24)
        }
        .menuStyle(.button)
        .buttonStyle(
          WorkHoverCardButtonStyle(
            cornerRadius: 6, fillOpacity: 0.045, hoverFillOpacity: 0.085, borderOpacity: 0,
            hoverBorderOpacity: 0.12))
        .menuIndicator(.hidden)
        .fixedSize()
        .help("权限模式").accessibilityLabel("权限模式")
        .accessibilityValue(
          store.permission == "ask" ? "按需确认" : store.permission == "full" ? "完全访问" : "只读")
      }
      modelPicker(compact: compact)
      Spacer(minLength: 1)
      Button("任务工具", systemImage: "point.3.connected.trianglepath.dotted") {
        store.taskTools = true
      }
      .labelStyle(.iconOnly)
      .buttonStyle(WorkHoverIconButtonStyle())
      .help("任务工具")
      if active {
        if store.queueConstraint(
          row, hasMedia: store.media[row.id]?.isEmpty == false, hasMaterial: row.context.hasMaterial
        ) == nil {
          Menu {
            Button("补充给当前任务") { store.edit(row.id) { $0.queueWhileBusy = false } }
            Button("完成后发送") { store.edit(row.id) { $0.queueWhileBusy = true } }
          } label: {
            HStack(spacing: 3) {
              Image(
                systemName: queue
                  ? "text.line.first.and.arrowtriangle.forward" : "arrow.turn.up.left")
              Image(systemName: "chevron.down")
                .font(.system(size: 9, weight: .semibold))
                .foregroundStyle(.secondary)
            }
          }
          .menuStyle(.button)
          .buttonStyle(WorkHoverIconButtonStyle(width: 32, height: 26, horizontalPadding: 4))
          .menuIndicator(.hidden)
          .fixedSize()
          .accessibilityLabel("运行中发送方式")
          .accessibilityValue(sendLabel).help(sendLabel + " · ⌥↩ 立即补充")
        }
      }
      Group {
        let context = store.snapshot?.context ?? row.current?.usage ?? .null
        let meter = ContextReading(context)
        let provider = store.providers.first { $0.id == store.provider }
        let options = ContextBudget.options(provider?.context_budgets ?? [])
        Button {
          usage.toggle()
        } label: {
          HStack(spacing: 4) {
            if meter.budget > 0 {
              Label {
                Text(meter.percent).monospacedDigit()
              } icon: {
                Image(systemName: meter.symbol).foregroundStyle(meter.tint)
              }.fixedSize()
            } else {
              Image(systemName: "gauge.with.dots.needle.0percent")
            }
          }
        }
        .buttonStyle(WorkHoverIconButtonStyle(width: 32, height: 26, horizontalPadding: 6))
        .accessibilityLabel("上下文用量").accessibilityValue(meter.summary)
          .help(meter.budget == 0 && active ? "正在计算上下文用量…" : meter.summary).popover(
            isPresented: $usage
          ) {
            VStack(alignment: .leading, spacing: 10) {
              if meter.budget > 0 {
                UsageDetails(context: context)
                if meter.ratio >= 0.75 {
                  WorkIssue("上下文接近上限，后续轮次将自动整理压缩历史步骤，或可点击下方「新开干净上下文」。")
                    .font(.caption)
                }
              } else {
                Text(active ? "正在计算上下文用量…" : "暂无上下文用量").foregroundStyle(.secondary)
              }
              Divider()
              if !welcome {
                Picker(
                  "上下文范围",
                  selection: Binding(
                    get: { row.context.scope },
                    set: { scope in
                      store.edit(row.id) {
                        var options = $0.context
                        options.scope = scope
                        $0.draftContext = options
                      }
                    })
                ) {
                  ForEach(HistoryScope.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                }
                if row.context.scope == .picked {
                  if store.availableMaterials.isEmpty {
                    Text("当前没有可选材料").foregroundStyle(.secondary)
                  } else {
                    Menu("选择材料") {
                      ForEach(store.availableMaterials) { item in
                        Button(item.label) { store.reference(item) }
                      }
                    }
                  }
                }
              }
              if !options.isEmpty {
                Picker(
                  "上下文长度",
                  selection: Binding(
                    get: { ContextBudget.match(store.budget, in: options) ?? 0 },
                    set: {
                      store.budget = $0 == 0 ? nil : $0
                      store.saveChoice()
                    }
                  )
                ) {
                  Text(
                    (provider?.context_window ?? 0) > 0
                      ? "自动 · " + ContextBudget.label(provider?.context_window ?? 0) : "自动"
                  ).tag(0)
                  ForEach(options, id: \.self) { n in Text(ContextBudget.label(n)).tag(n) }
                }
              }
              if !active && !busy {
                Divider()
                Button("新开干净上下文") {
                  usage = false
                  store.creating = true
                }
                if !welcome
                  && (!row.turns.isEmpty || !row.context.references.isEmpty
                    || store.media[row.id]?.isEmpty == false || store.uploads[row.id] != nil)
                {
                  Button("清空对话", role: .destructive) {
                    usage = false
                    Task { @MainActor in
                      await Task.yield()
                      guard row.id == store.selected else { return }
                      store.remove([row], clearOnly: true)
                    }
                  }
                }
              }
            }.padding(16).frame(width: 296)
          }
      }
      if active {
        Button("停止", systemImage: "stop.circle.fill") { store.decide("cancel") }.labelStyle(
          .iconOnly
        ).buttonStyle(.borderless).imageScale(.large).controlSize(.large)
          .help("停止任务").disabled(store.deciding.contains(row.current?.id ?? ""))
      }
      if busy {
        ProgressView().controlSize(.small)
      } else if !active || (hasContent && !disconnected && !reconnecting) {
        let ready = hasContent && !reconnecting && !disconnected && !welcome && hasEnabledModel
        Button {
          send()
        } label: {
          Image(systemName: active && queue ? "plus" : "paperplane.fill")
            .font(.system(size: 12, weight: .semibold))
            .foregroundStyle(ready ? Color.white : Color.secondary)
            .rotationEffect(.degrees(sendLaunching ? 10 : 0))
            .offset(
              x: sendLaunching ? 9 : (active && queue ? 0 : -0.5),
              y: sendLaunching ? -9 : (active && queue ? 0 : 0.5)
            )
            .scaleEffect(sendLaunching ? 0.72 : 1.0)
            .opacity(sendLaunching ? 0.2 : 1.0)
            .frame(width: 28, height: 28)
            .background(
              Circle().fill(
                ready
                  ? Color.accentColor.opacity(hoveringSend ? 0.86 : 1.0)
                  : Color.primary.opacity(0.10))
            )
            .scaleEffect(!reduceMotion && ready && hoveringSend ? 1.05 : 1.0)
            .clipShape(Circle())
            .onHover { hoveringSend = $0 }
            .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: hoveringSend)
        }
        .buttonStyle(.plain)
        .disabled(!ready)
        .accessibilityLabel(sendLabel)
        .help(disconnected || welcome ? blockedReason : sendLabel)
      }
    }
    .onChange(of: store.sendLaunch) { _, effect in
      if effect?.owner == row.id { triggerSendLaunch() }
    }
  }
  func modelPicker(compact: Bool) -> some View {
    let selected = store.providers.first { $0.id == store.provider }
    let title = store.model.isEmpty ? "选择模型" : ModelDisplay.name(store.model)
    return Button {
      choosingModel = true
    } label: {
      HStack(spacing: 6) {
        if let icon = ModelSource.preset(for: selected?.base_url ?? "")?.icon {
          ProviderBadge(icon: icon, size: 16)
        } else {
          Image(systemName: "cpu")
        }
        Text(title.shortened(to: compact ? 60 : 154, font: .preferredFont(forTextStyle: .body)))
          .lineLimit(1).truncationMode(.middle)
        Image(systemName: "chevron.down")
          .font(.system(size: 9, weight: .semibold))
          .foregroundStyle(.secondary)
      }
      .padding(.horizontal, 6)
      .frame(minHeight: 26)
    }
    .buttonStyle(
      WorkHoverCardButtonStyle(
        cornerRadius: 6, fillOpacity: 0, hoverFillOpacity: 0.06, borderOpacity: 0,
        hoverBorderOpacity: 0))
    .accessibilityIdentifier("work.modelPicker").help("切换模型 · " + title)
      .accessibilityLabel("选择模型").accessibilityValue(title)
      .popover(isPresented: $choosingModel, arrowEdge: .top) {
        QuickModelPicker(store: store) { preset in
          choosingModel = false
          configure = preset
        }
      }
      .sheet(item: $configure) { preset in
        VStack {
          HStack {
            Text("添加模型").font(.headline)
            Spacer()
            Button("完成") { configure = nil }.keyboardShortcut(.cancelAction)
          }
          ModelsSettings(store: store, preset: preset, selectAfterSave: true)
        }.padding(18).frame(width: 580, height: 490)
      }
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
    guard let row = chat, let window = NSApp.keyWindow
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
    guard let row = chat, let window = NSApp.keyWindow else { return }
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
    guard let server = servers.first(where: { $0.id == row.serverId }),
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
