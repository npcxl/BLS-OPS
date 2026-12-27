import Quartz
import SwiftUI
import UniformTypeIdentifiers

struct RemoteFilePreviewData: Identifiable {
  let id = UUID()
  let file: RemoteFile
  let tempURL: URL
  let image: NSImage?
  let text: String?
  let truncated: Bool
  let binary: Bool
}

struct ServiceFileRequest: Identifiable {
  enum Action { case open, reveal }
  let id = UUID()
  let owner, session, path: String
  let action: Action
  typealias Location = (directory: String, name: String?)
  var location: Location? = nil

  // Opening follows a symlink like dev. Revealing selects the link itself without
  // downloading its target. Only open a regular file after confirming its type.
  func locate(in runtime: OpsRuntime) async throws -> Location {
    if let location { return location }
    func stat(_ path: String) async throws -> RemoteFile {
      try await runtime.call(
        "sftp_stat", ["sessionId": .string(session), "path": .string(path)]
      ).decode(RemoteFile.self)
    }
    var item = try await stat(path)
    if action == .open, item.kind == "symlink" {
      let resolved = try await runtime.call(
        "sftp_realpath", ["sessionId": .string(session), "path": .string(item.path)]).text
      guard ServiceDetailFacts.valid(resolved) else { throw WorkError("无法解析此符号链接。") }
      item = try await stat(resolved)
    }
    if item.path == "/" || (action == .open && item.folder) { return (item.path, nil) }
    guard action == .reveal || item.kind == "file" else {
      throw WorkError("此路径不是可打开的目录或文件。")
    }
    return ((item.path as NSString).deletingLastPathComponent, item.name)
  }
}

extension Workspace {
  func browseRemote(
    _ path: String, session: String, action: ServiceFileRequest.Action = .open,
    location: ServiceFileRequest.Location? = nil
  ) {
    guard self.session == session, !session.isEmpty, !selected.isEmpty,
      ServiceDetailFacts.valid(path) else { return }
    remoteFolder = nil
    serviceConfig = ServiceFileRequest(
      owner: selected, session: session, path: path, action: action, location: location)
    inspect(.files)
  }
}

private struct FileSelection: Identifiable {
  let id = UUID()
  let path: String
  let preview: Bool
}

struct RemoteFiles: View {
  let store: Workspace
  let session: String
  let scope: String
  @State var files = [RemoteFile]()
  @State var path = ""
  @State var busy = false
  @State private var selection: FileSelection?
  var body: some View {
    VStack {
      HStack {
        Button("上一级", systemImage: "arrow.up") {
          load((path as NSString).deletingLastPathComponent)
        }
        .labelStyle(.iconOnly)
        .buttonStyle(WorkHoverIconButtonStyle())
        .disabled(path.isEmpty || path == "/")
        .help("上一级目录")
        TextField("远程目录", text: $path)
          .textFieldStyle(.roundedBorder)
          .multilineTextAlignment(.leading)
          .onSubmit { load(path) }
        Button("刷新", systemImage: "arrow.clockwise") { load(path) }
          .labelStyle(.iconOnly)
          .buttonStyle(WorkHoverIconButtonStyle())
          .help("刷新目录")
      }.padding([.horizontal, .top], 12).disabled(busy)
      FileList(
        files: files, store: store, session: session, open: load, refresh: { load(path) },
        scope: scope, selection: $selection,
        onPreview: { data in
          store.remoteEditor = RemoteEditor(
            store: store, session: session, path: data.file.path, preview: data)
        }
      )
      .overlay {
        if busy {
          ProgressView()
        } else if files.isEmpty && !path.isEmpty {
          ContentUnavailableView("此目录为空", systemImage: "folder")
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
      }
    }
    .onChange(of: store.remoteFileRevision) { _, _ in load(path) }
    .onChange(of: store.remoteFolder?.path) { _, _ in
      if let target = takeFolder() { load(target) }
    }
    .onChange(of: store.serviceConfig?.id) { _, _ in
      if let target = takeConfig() { load(target.path, request: target) }
    }
    .task {
      let requested = takeConfig()
      let folder = takeFolder()
      let initial = requestID
      do {
        let root = try await store.runtime.call("sftp_open", ["sessionId": .string(session)])
        guard !Task.isCancelled, initial == requestID else { return }
        if let requested {
          load(requested.path, request: requested)
          return
        }
        load(folder ?? store.fileFolders[scope] ?? root.text)
      } catch {
        if !Task.isCancelled && initial == requestID { store.error = error.localizedDescription }
      }
    }
  }
  // Consume the request before opening SFTP so a failed connection cannot replay it later.
  private func takeFolder() -> String? {
    guard let target = store.remoteFolder, target.owner == scope, target.session == session,
      store.selectedTab == .files, store.session == session, store.toolScope == scope
    else { return nil }
    store.remoteFolder = nil
    return target.path
  }
  private func takeConfig() -> ServiceFileRequest? {
    guard let target = store.serviceConfig, target.owner == scope, target.session == session,
      store.selectedTab == .files, store.session == session, store.toolScope == scope
    else { return nil }
    store.serviceConfig = nil
    return target
  }
  @State private var requestID = UUID()
  func load(_ folder: String) { load(folder, request: nil) }
  private func load(_ folder: String, request: ServiceFileRequest?) {
    let id = UUID()
    requestID = id
    selection = nil
    busy = true
    store.perform {
      @MainActor func current() -> Bool {
        requestID == id && store.session == session && store.toolScope == scope
          && store.inspector && store.selectedTab == .files
      }
      defer { if requestID == id { busy = false } }
      do {
        let location = try await request?.locate(in: store.runtime)
        guard current() else { return }
        let data = try await store.runtime.call(
          "sftp_list_dir", ["sessionId": .string(session), "path": .string(location?.directory ?? folder)])
        guard current() else { return }
        files = try data["entries"].decode([RemoteFile].self)
        path = data["path"].text
        store.fileFolders[scope] = path
        if let name = location?.name, let request {
          // SFTP canonicalizes parent directories. Match within this listing
          // instead of comparing a possibly aliased full path.
          guard let item = files.first(where: { $0.name == name }),
            request.action == .reveal || item.kind == "file"
          else { throw WorkError("当前目录中未找到目标 " + request.path) }
          selection = FileSelection(path: item.path, preview: request.action == .open)
        }
      } catch {
        if current() { throw error }
      }
    }
  }
}
extension RemoteFile {
  fileprivate var folder: Bool { kind == "dir" || kind == "directory" }
  fileprivate var safeName: String {
    let base = (name as NSString).lastPathComponent.replacingOccurrences(of: ":", with: "_")
    return ["", ".", "..", "/"].contains(base) ? "download" : base
  }
}
private final class FileRows: NSTableView {
  var preview: (() -> Void)?
  override func keyDown(with event: NSEvent) {
    if event.keyCode == 49 { preview?() } else { super.keyDown(with: event) }
  }
}
private struct FileList: NSViewRepresentable {
  let files: [RemoteFile]
  let store: Workspace
  let session: String
  let open: (String) -> Void
  let refresh: () -> Void
  let scope: String
  @Binding var selection: FileSelection?
  let onPreview: (RemoteFilePreviewData) -> Void
  func makeCoordinator() -> Coordinator { Coordinator(self) }
  func makeNSView(context: Context) -> NSScrollView {
    let scroll = NSScrollView()
    let table = FileRows()
    for (id, title, width) in [("name", "名称", 225.0), ("size", "大小", 90.0)] {
      let c = NSTableColumn(identifier: .init(id))
      c.title = title
      c.width = width
      table.addTableColumn(c)
    }
    let coord = context.coordinator
    table.delegate = coord
    table.dataSource = coord
    table.target = coord
    table.doubleAction = #selector(Coordinator.activate)
    table.preview = { [weak coord] in coord?.preview() }
    table.setDraggingSourceOperationMask(.copy, forLocal: false)
    let menu = NSMenu()
    menu.addItem(withTitle: "编辑…", action: #selector(Coordinator.editFile), keyEquivalent: "")
      .target = coord
    menu.addItem(withTitle: "引用到对话", action: #selector(Coordinator.reference), keyEquivalent: "")
      .target = coord
    menu.addItem(withTitle: "复制远程路径", action: #selector(Coordinator.copyPath), keyEquivalent: "")
      .target = coord
    menu.addItem(
      withTitle: "生成 Compose 部署计划", action: #selector(Coordinator.deploy), keyEquivalent: ""
    ).target = coord
    menu.addItem(.separator())
    let trash = menu.addItem(
      withTitle: "移入远端回收站", action: #selector(Coordinator.trash), keyEquivalent: "")
    trash.target = coord
    trash.attributedTitle = NSAttributedString(
      string: trash.title, attributes: [.foregroundColor: NSColor.systemRed])
    table.menu = menu
    table.rowHeight = 26
    table.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
    coord.table = table
    scroll.documentView = table
    scroll.hasVerticalScroller = true
    return scroll
  }
  func updateNSView(_ scroll: NSScrollView, context: Context) {
    let old = context.coordinator.owner.files
    context.coordinator.owner = self
    if old != files { context.coordinator.table?.reloadData() }
    if let selection {
      Task { @MainActor [weak co = context.coordinator] in
        guard let co, co.owner.selection?.id == selection.id, let table = co.table,
          table.window != nil, co.active,
          let row = co.owner.files.firstIndex(where: { $0.path == selection.path })
        else { return }
        co.owner.selection = nil
        table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
        table.scrollRowToVisible(row)
        if selection.preview { co.preview() } else { table.window?.makeFirstResponder(table) }
      }
    }
  }
  static func dismantleNSView(_ view: NSScrollView, coordinator: Coordinator) {
    coordinator.cleanup()
  }
  @MainActor
  final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate,
    @preconcurrency QLPreviewPanelDataSource
  {
    var owner: FileList
    weak var table: NSTableView?
    var active: Bool {
      owner.store.session == owner.session && owner.store.toolScope == owner.scope
        && owner.store.inspector && owner.store.selectedTab == .files
    }
    private var previewID = UUID()
    var local: URL?
    var promises = [Promise]()
    init(_ owner: FileList) { self.owner = owner }
    func numberOfRows(in tableView: NSTableView) -> Int { owner.files.count }
    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
      let file = owner.files[row]
      let name = column?.identifier.rawValue == "name"
      let id = NSUserInterfaceItemIdentifier(name ? "filename" : "size")
      let cell: NSTableCellView
      if let item = tableView.makeView(withIdentifier: id, owner: nil) as? NSTableCellView {
        cell = item
      } else {
        cell = NSTableCellView()
        cell.identifier = id
        let text = NSTextField(labelWithString: "")
        text.lineBreakMode = .byTruncatingMiddle
        text.translatesAutoresizingMaskIntoConstraints = false
        cell.addSubview(text)
        cell.textField = text
        if name {
          let icon = NSImageView()
          icon.translatesAutoresizingMaskIntoConstraints = false
          cell.addSubview(icon)
          cell.imageView = icon
          NSLayoutConstraint.activate([
            icon.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
            icon.leadingAnchor.constraint(equalTo: cell.leadingAnchor),
            icon.widthAnchor.constraint(equalToConstant: 17),
            icon.heightAnchor.constraint(equalToConstant: 16),
          ])
        }
        NSLayoutConstraint.activate([
          text.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: name ? 22 : 0),
          text.trailingAnchor.constraint(equalTo: cell.trailingAnchor),
          text.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
        ])
      }
      if name {
        let type: UTType =
          file.folder
          ? .folder : (UTType(filenameExtension: (file.name as NSString).pathExtension) ?? .data)
        cell.imageView?.image = NSWorkspace.shared.icon(for: type)
        cell.imageView?.setAccessibilityLabel(file.folder ? "目录" : "文件")
        cell.toolTip = file.name
        cell.textField?.stringValue = file.name
      } else {
        cell.textField?.stringValue =
          file.folder
          ? "—"
          : ByteCountFormatter.string(fromByteCount: Int64(clamping: file.size), countStyle: .file)
      }
      return cell
    }
    func row(_ n: Int?) -> RemoteFile? {
      guard let n, owner.files.indices.contains(n) else { return nil }
      return owner.files[n]
    }
    @objc func reference() {
      guard let file = row(table?.clickedRow), owner.store.session == owner.session else { return }
      owner.store.reference(
        TextReference(id: "path:" + file.path, kind: "远程路径", text: file.path))
    }
    @objc func copyPath() { if let file = row(table?.clickedRow) { copyText(file.path) } }
    @objc func activate() {
      guard let f = row(table?.clickedRow) else { return }
      if f.folder { owner.open(f.path) }
      else if f.kind == "symlink" { follow(f, forceEdit: false) }
      else if f.opensInEditor { edit(f) }
      else { preview() }
    }
    @objc func editFile() {
      guard let f = row(table?.clickedRow) else { return }
      if f.kind == "symlink" { follow(f, forceEdit: true) } else { edit(f) }
    }
    func edit(_ file: RemoteFile) {
      guard active else { return }
      guard file.kind == "file" else {
        owner.store.error = "请选择普通文本文件。"
        return
      }
      previewID = UUID()
      owner.store.remoteEditor = RemoteEditor(
        store: owner.store, session: owner.session, path: file.path)
    }
    func follow(_ file: RemoteFile, forceEdit: Bool) {
      let id = UUID()
      previewID = id
      let model = owner
      model.store.perform {
        let target = try await model.store.runtime.call(
          "sftp_realpath", ["sessionId": .string(model.session), "path": .string(file.path)])
        let resolved = try await model.store.runtime.call(
          "sftp_stat", ["sessionId": .string(model.session), "path": target]
        ).decode(RemoteFile.self)
        guard self.active, self.previewID == id, self.table?.window != nil else { return }
        if resolved.folder { model.open(resolved.path) }
        else if forceEdit || resolved.opensInEditor { self.edit(resolved) }
        else { model.store.browseRemote(resolved.path, session: model.session) }
      }
    }
    @objc func deploy() {
      guard let f = row(table?.clickedRow), owner.store.session == owner.session else { return }
      guard ComposeReview.matches(f.path) else {
        owner.store.error = "请选择 compose.yaml、compose.yml 或 docker-compose.yml 文件。"
        return
      }
      owner.store.prepareCompose(f.path)
    }
    @objc func trash() {
      guard owner.store.permission != "readonly" else {
        owner.store.error = "只读模式不允许删除远程文件。"
        return
      }
      guard let f = row(table?.clickedRow), let window = table?.window else { return }
      let a = NSAlert()
      a.messageText = "将「" + f.name + "」移入远端回收站？"
      a.addButton(withTitle: "移入回收站").hasDestructiveAction = true
      a.addButton(withTitle: "取消")
      let model = owner
      model.store.perform {
        guard await a.beginSheetModal(for: window) == .alertFirstButtonReturn else { return }
        guard model.store.permission != "readonly", model.store.session == model.session else {
          throw WorkError("连接或权限发生变化。")
        }
        try await model.store.runtime.call(
          "trash_move", ["sessionId": .string(model.session), "path": .string(f.path)])
        model.refresh()
      }
    }
    func preview() {
      guard let f = row(table?.selectedRow), !f.folder else { return }
      if let panel = QLPreviewPanel.shared(), panel.isVisible, panel.dataSource === self {
        panel.orderOut(nil)
        cleanup()
        return
      }
      let model = owner
      let id = UUID()
      previewID = id
      model.store.perform {
        guard self.previewID == id, self.active else { return }
        self.cleanup()
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(
          at: dir, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        let target = dir.appendingPathComponent(f.safeName)
        do {
          try await model.store.runtime.call(
            "sftp_download_file",
            [
              "sessionId": .string(model.session), "path": .string(f.path),
              "localPath": .string(target.path),
            ])
          guard self.table?.window != nil, self.active, self.previewID == id,
            self.row(self.table?.selectedRow)?.path == f.path else {
            try? FileManager.default.removeItem(at: dir)
            return
          }
          let ext = (f.name as NSString).pathExtension.lowercased()
          let utType = ext.isEmpty ? nil : UTType(filenameExtension: ext)
          let isRichMedia =
            utType?.conforms(to: .pdf) == true || utType?.conforms(to: .audiovisualContent) == true
          if isRichMedia, self.table?.window != nil, let panel = QLPreviewPanel.shared() {
            self.local = target
            panel.dataSource = self
            panel.reloadData()
            panel.makeKeyAndOrderFront(nil)
            return
          }
          if utType?.conforms(to: .image) == true, let img = NSImage(contentsOf: target) {
            self.local = target
            self.owner.onPreview(
              RemoteFilePreviewData(
                file: f, tempURL: target, image: img, text: nil, truncated: false, binary: false))
            return
          }
          let handle = try FileHandle(forReadingFrom: target)
          defer { try? handle.close() }
          let maxBytes = 512 * 1024
          let raw = (try? handle.read(upToCount: maxBytes + 1)) ?? Data()
          let truncated = raw.count > maxBytes
          let sample = truncated ? raw.prefix(maxBytes) : raw
          let hasNul = sample.prefix(8192).contains(0)
          if hasNul {
            self.local = target
            self.owner.onPreview(
              RemoteFilePreviewData(
                file: f, tempURL: target, image: nil, text: nil, truncated: false, binary: true))
          } else {
            let decoded =
              String(data: sample, encoding: .utf8)
              ?? String(decoding: sample, as: UTF8.self)
            self.local = target
            self.owner.onPreview(
              RemoteFilePreviewData(
                file: f, tempURL: target, image: nil, text: decoded, truncated: truncated,
                binary: false))
          }
        } catch {
          try? FileManager.default.removeItem(at: dir)
          if self.active && self.previewID == id { throw error }
        }
      }
    }
    func cleanup() {
      if let local {
        try? FileManager.default.removeItem(at: local.deletingLastPathComponent())
        self.local = nil
      }
    }
    func numberOfPreviewItems(in panel: QLPreviewPanel!) -> Int { local == nil ? 0 : 1 }
    func previewPanel(_ panel: QLPreviewPanel!, previewItemAt index: Int) -> (any QLPreviewItem)! {
      local as NSURL?
    }
    func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> (
      any NSPasteboardWriting
    )? {
      let f = owner.files[row]
      guard !f.folder else { return nil }
      let p = Promise(file: f, runtime: owner.store.runtime, session: owner.session)
      promises = [p]
      let provider = NSFilePromiseProvider(fileType: UTType.data.identifier, delegate: p)
      provider.userInfo = p
      return provider
    }
  }
}
// AppKit's ObjC completion is not annotated Sendable. Hand ownership to
// one task and call it exactly once on the promised main operation queue.
private struct PromiseReply: @unchecked Sendable {
  let complete: (Error?) -> Void
}
private final class Promise: NSObject, NSFilePromiseProviderDelegate {
  let file: RemoteFile
  let runtime: OpsRuntime
  let session: String
  init(file: RemoteFile, runtime: OpsRuntime, session: String) {
    self.file = file
    self.runtime = runtime
    self.session = session
  }
  func filePromiseProvider(_ provider: NSFilePromiseProvider, fileNameForType fileType: String)
    -> String
  { file.safeName }
  func operationQueue(for provider: NSFilePromiseProvider) -> OperationQueue { .main }
  func filePromiseProvider(
    _ provider: NSFilePromiseProvider, writePromiseTo url: URL,
    completionHandler finish: @escaping (Error?) -> Void
  ) {
    let args: Args = [
      "sessionId": .string(session), "path": .string(file.path), "localPath": .string(url.path),
    ]
    let runtime = runtime
    let reply = PromiseReply(complete: finish)
    // AppKit delivers promises on the main operation queue. Only the Rust
    // worker touches the network; complete the promise on the main actor.
    Task { @MainActor in
      do {
        try await runtime.call("sftp_download_file", args)
        reply.complete(nil)
      } catch { reply.complete(error) }
    }
  }
}
struct ChangesView: View {
  let store: Workspace
  @State var rows = [JSON]()
  @State var detail: JSON = .null
  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      let activeID = detail["summary"]["id"].text.isEmpty
        ? (store.pendingChange[store.selected] ?? rows.first?["id"].text ?? "")
        : detail["summary"]["id"].text
      List(rows.indices, id: \.self) { i in
        let row = rows[i]
        let selected = row["id"].text == activeID
        Button {
          store.pendingChange[store.selected] = row["id"].text
        } label: {
          HStack(spacing: 8) {
            if row["tool"] == "editor" {
              Label("编辑器保存", systemImage: "square.and.pencil")
                .font(.caption).foregroundStyle(.secondary)
            }
            Text(row["path"].text)
              .font(.callout.monospaced())
              .lineLimit(1)
              .truncationMode(.middle)
            Spacer()
            HStack(spacing: 4) {
              Text("+\(row["additions"].text)").foregroundStyle(.green)
              Text("−\(row["deletions"].text)").foregroundStyle(.red)
            }
            .font(.caption.monospacedDigit())
          }
          .padding(.horizontal, 8)
          .padding(.vertical, 4)
        }
        .buttonStyle(
          WorkHoverCardButtonStyle(
            cornerRadius: 6, fillOpacity: selected ? 0.08 : 0, hoverFillOpacity: 0.05,
            borderOpacity: 0, hoverBorderOpacity: 0, selected: selected))
      }.frame(maxHeight: detail == .null ? .infinity : 136).scrollContentBackground(.hidden).overlay
      {
        if rows.isEmpty {
          ContentUnavailableView("当前任务暂无文件变更", systemImage: "doc.text")
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
      }
      if detail != .null {
        let item = detail["summary"]
        HStack(spacing: 8) {
          Text(item["path"].text)
            .font(.caption.monospaced())
            .foregroundStyle(.secondary)
            .lineLimit(1)
            .truncationMode(.middle)
          Spacer(minLength: 4)
          Button("复制路径", systemImage: "doc.on.doc") {
            store.copyInChat(item["path"].text)
          }
          .labelStyle(.iconOnly)
          .buttonStyle(WorkHoverIconButtonStyle(width: 22, height: 22))
          .help("复制路径")
          Button("复制差异", systemImage: "plus.forwardslash.minus") {
            store.copyInChat(
              lines.map {
                ($0["kind"] == "add" ? "+" : $0["kind"] == "del" ? "-" : " ") + $0["text"].text
              }.joined(separator: "\n"))
          }
          .labelStyle(.iconOnly)
          .buttonStyle(WorkHoverIconButtonStyle(width: 22, height: 22))
          .disabled(lines.isEmpty)
          .help("复制差异补丁")
        }
        .padding(.horizontal, 10)
        Divider()
        FileDiffLines(lines: lines)
        if !detail["limits"].list.isEmpty {
          Text(detail["limits"].list.map(\.text).joined(separator: "\n")).foregroundStyle(
            .secondary)
            .font(.caption)
            .padding(.horizontal, 10)
        }
        if item["backupVerified"].flag {
          HStack {
            Spacer()
            Button("在对话中还原备份…", systemImage: "arrow.uturn.backward") {
              store.inspectorExpanded = false
              store.draft = "请核对服务器和备份 \(item["backupPath"].text)，确认后将 \(item["path"].text) 还原并验证结果。"
              store.focusInput()
            }
          }
          .padding([.horizontal, .bottom], 10)
        }
      }
    }.task(id: [
      store.selected, store.inspectedTurn?.id ?? "", store.pendingChange[store.selected] ?? "",
      String(store.snapshot?.updatedAt ?? 0), String(store.remoteFileRevision),
    ]) {
      let owner = store.selected
      let change = store.pendingChange[owner]
      let id = store.inspectedTurn?.id
      guard !owner.isEmpty else {
        rows = []
        detail = .null
        return
      }
      do {
        let list = try await Self.changes(store.runtime, owner: owner, turn: id)
        try Task.checkCancellation()
        guard owner == store.selected, store.inspectedTurn?.id == id,
          change == store.pendingChange[owner]
        else { return }
        rows = list
        guard let target = list.first(where: { $0["id"].text == change }) ?? list.first else {
          detail = .null
          return
        }
        if detail["summary"]["id"] != target["id"] { detail = .null }
        let value = try await store.runtime.call(
          "agent_file_change_detail", ["changeId": target["id"]])
        try Task.checkCancellation()
        if owner == store.selected, store.inspectedTurn?.id == id,
          change == store.pendingChange[owner]
        {
          detail = value
        }
      } catch is CancellationError {} catch {
        if !Task.isCancelled { store.error = error.localizedDescription }
      }
    }
  }
  // The editor has its own batch, including in conversations with no agent run.
  static func changes(_ runtime: OpsRuntime, owner: String, turn: String?) async throws -> [JSON] {
    var rows = [JSON]()
    for task in [turn, "editor"].compactMap({ $0 }) {
      let batch = try await runtime.call(
        "agent_file_changes", ["workspaceId": .string(owner), "taskId": .string(task)])
      rows.append(contentsOf: batch.list)
    }
    return rows
  }
  var lines: [JSON] { detail["diff"]["hunks"].list.flatMap { $0["lines"].list } }
}

struct FileDiffLines: View {
  let lines: [JSON]
  var body: some View {
    GeometryReader { area in
      ScrollView([.horizontal, .vertical]) {
        LazyVStack(alignment: .leading, spacing: 0) {
          ForEach(lines.indices, id: \.self) { index in
            let line = lines[index]
            let add = line["kind"] == "add"
            let del = line["kind"] == "del"
            let tint = add ? Color.green : del ? Color.red : .clear
            HStack(spacing: 7) {
              Text(line["oldNo"].text).frame(minWidth: 24, alignment: .trailing).foregroundStyle(
                .secondary)
              Text(line["newNo"].text).frame(minWidth: 24, alignment: .trailing).foregroundStyle(
                .secondary)
              Text(add ? "+" : del ? "−" : " ").foregroundStyle(tint).accessibilityLabel(
                add ? "新增" : del ? "删除" : "未修改")
              Text(line["text"].text).fixedSize().textSelection(.enabled)
              Spacer(minLength: 2)
            }.font(.callout.monospaced()).padding(.horizontal, 5).padding(.vertical, 3)
              .frame(minWidth: area.size.width, alignment: .leading)
              .background(add ? Color.green.opacity(0.08) : del ? Color.red.opacity(0.08) : Color.clear)

          }
        }
      }
    }
  }
}

struct RemoteFilePreviewSheet: View {
  let store: Workspace
  let data: RemoteFilePreviewData
  let editor: RemoteEditor
  @Environment(\.dismiss) private var dismiss
  @State private var copied = false
  @State private var exportFailure: String?

  var body: some View {
    VStack(spacing: 0) {
      HStack(spacing: 10) {
        Image(systemName: data.image != nil ? "photo" : (data.binary ? "doc.zipper" : "doc.text"))
          .font(.title2).foregroundStyle(.secondary)
        VStack(alignment: .leading, spacing: 2) {
          Text(data.file.name).font(.headline).lineLimit(1)
          Text(
            "\(data.file.path) · \(ByteCountFormatter.string(fromByteCount: Int64(clamping: data.file.size), countStyle: .file))"
          )
          .font(.caption.monospaced())
          .foregroundStyle(.secondary)
          .lineLimit(1)
          .truncationMode(.middle)
        }
        Spacer()
        Button("引用到对话", systemImage: "text.quote") {
          if let text = data.text, !text.isEmpty {
            store.reference(
              TextReference(
                id: "file:" + data.file.path, kind: "远程文件",
                text: data.file.path + "\n" + String(text.prefix(4000))))
          } else {
            store.reference(
              TextReference(id: "path:" + data.file.path, kind: "远程路径", text: data.file.path))
          }
          dismiss()
        }
        if let text = data.text {
          Button("编辑", systemImage: "square.and.pencil") { editor.editing = true }
            .keyboardShortcut("e")
            .disabled(!editor.connected(store) || data.file.size > RemoteEditor.limit)
            .help(data.file.size > RemoteEditor.limit ? "仅支持编辑 2 MiB 以内的文件" : "编辑远程文件  ⌘E")
          Button(copied ? "已复制" : "复制内容", systemImage: copied ? "checkmark" : "doc.on.doc") {
            copyText(text)
            copied = true
            Task { @MainActor in
              try? await Task.sleep(for: .seconds(2))
              copied = false
            }
          }
        }
        Button("保存本地…", systemImage: "square.and.arrow.down") {
          let panel = NSSavePanel()
          panel.nameFieldStringValue = data.file.name
          if panel.runModal() == .OK, let dest = panel.url {
            do {
              let manager = FileManager.default
              if manager.fileExists(atPath: dest.path) {
                let dir = try manager.url(
                  for: .itemReplacementDirectory, in: .userDomainMask,
                  appropriateFor: dest, create: true)
                defer { try? manager.removeItem(at: dir) }
                let staged = dir.appendingPathComponent("download")
                try manager.copyItem(at: data.tempURL, to: staged)
                _ = try manager.replaceItemAt(dest, withItemAt: staged)
              } else {
                try manager.copyItem(at: data.tempURL, to: dest)
              }
            } catch { exportFailure = error.localizedDescription }
          }
        }
        Button("关闭", systemImage: "xmark") { dismiss() }
          .labelStyle(.iconOnly)
          .keyboardShortcut(.cancelAction)
      }
      .padding(14)

      Divider()

      if let exportFailure {
        Text(exportFailure).foregroundStyle(.red).textSelection(.enabled).padding(10)
      }
      if let image = data.image {
        ScrollView([.horizontal, .vertical]) {
          Image(nsImage: image)
            .resizable()
            .scaledToFit()
            .frame(maxWidth: 680, maxHeight: 460)
            .padding(16)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
      } else if let text = data.text {
        VStack(alignment: .leading, spacing: 0) {
          if data.truncated {
            Text("文件较大，仅展示前 512 KB 内容。")
              .font(.caption)
              .foregroundStyle(.secondary)
              .padding(.horizontal, 14)
              .padding(.vertical, 6)
            Divider()
          }
          if text.isEmpty {
            ContentUnavailableView("空文件", systemImage: "doc.text", description: Text("该文件当前没有任何内容。"))
              .frame(maxWidth: .infinity, maxHeight: .infinity)
          } else {
            RemoteSourceText(value: .constant(text), editable: false, find: 0).clipped()
          }
        }
      } else {
        ContentUnavailableView(
          "二进制文件", systemImage: "doc.zipper",
          description: Text("无法作为文本直接预览，可点击右上角「保存本地…」后使用系统应用打开。"))
        .frame(maxWidth: .infinity, maxHeight: .infinity)
      }
    }
    .frame(width: 800, height: 520)
    .background(Color(nsColor: .textBackgroundColor))
  }
}
