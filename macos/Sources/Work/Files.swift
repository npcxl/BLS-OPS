import Quartz
import SwiftUI
import UniformTypeIdentifiers

struct RemoteFiles: View {
  let store: Workspace
  let session: String
  let scope: String
  @State var files = [RemoteFile]()
  @State var path = ""
  @State var busy = false
  var body: some View {
    VStack {
      HStack {
        Button("上一级", systemImage: "arrow.up") {
          load((path as NSString).deletingLastPathComponent)
        }.labelStyle(.iconOnly)
        TextField("远程目录", text: $path).onSubmit { load(path) }
        Button("刷新", systemImage: "arrow.clockwise") { load(path) }.labelStyle(.iconOnly)
      }.padding([.horizontal, .top], 12).disabled(busy)
      FileList(files: files, store: store, session: session, open: load, refresh: { load(path) })
        .overlay { if busy { ProgressView() } }
    }.task {
      do {
        let root = try await store.runtime.call("sftp_open", ["sessionId": .string(session)])
        if scope == store.selected, let target = store.remoteFolder, target.session == session {
          store.remoteFolder = nil
          load(target.path)
        } else {
          load(store.fileFolders[scope] ?? root.text)
        }
      } catch { store.error = error.localizedDescription }
    }
  }
  func load(_ folder: String) {
    busy = true
    store.perform {
      defer { busy = false }
      let data = try await store.runtime.call(
        "sftp_list_dir", ["sessionId": .string(session), "path": .string(folder)])
      guard store.session == session && store.toolScope == scope else { return }
      files = try data["entries"].decode([RemoteFile].self)
      path = data["path"].text
      store.fileFolders[scope] = path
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
      owner.store.appendDraft((file.folder ? "远程目录" : "远程文件") + "「" + file.path + "」")
    }
    @objc func copyPath() { if let file = row(table?.clickedRow) { copyText(file.path) } }
    @objc func activate() {
      guard let f = row(table?.clickedRow) else { return }
      if f.folder { owner.open(f.path) } else { preview() }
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
      model.store.perform {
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
          guard self.table?.window != nil, let panel = QLPreviewPanel.shared() else {
            try? FileManager.default.removeItem(at: dir)
            return
          }
          self.local = target
          panel.dataSource = self
          panel.reloadData()
          panel.makeKeyAndOrderFront(nil)
        } catch {
          try? FileManager.default.removeItem(at: dir)
          throw error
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
    VStack(alignment: .leading) {
      List(rows.indices, id: \.self) { i in
        let row = rows[i]
        Button {
          store.pendingChange[store.selected] = row["id"].text
        } label: {
          HStack {
            Text(row["path"].text).lineLimit(1).truncationMode(.middle)
            Spacer()
            Text("+\(row["additions"].text) −\(row["deletions"].text)")
          }
        }.buttonStyle(.plain)
      }.frame(maxHeight: detail == .null ? .infinity : 120).scrollContentBackground(.hidden).overlay
      {
        if rows.isEmpty { Text("当前任务暂无文件变更").foregroundStyle(.secondary) }
      }
      if detail != .null {
        FileDiffLines(lines: lines)
        if !detail["limits"].list.isEmpty {
          Text(detail["limits"].list.map(\.text).joined(separator: "\n")).foregroundStyle(
            .secondary)
        }
        let item = detail["summary"]
        if item["backupVerified"].flag {
          Button("在对话中还原备份…") {
            store.draft = "请核对服务器和备份 \(item["backupPath"].text)，确认后将 \(item["path"].text) 还原并验证结果。"
          }.padding()
        }
      }
    }.task(id: [
      store.selected, store.inspectedTurn?.id ?? "", store.pendingChange[store.selected] ?? "",
      String(store.snapshot?.updatedAt ?? 0),
    ]) {
      let owner = store.selected
      let change = store.pendingChange[owner]
      guard let id = store.inspectedTurn?.id else {
        rows = []
        detail = .null
        return
      }
      do {
        let list = try await store.runtime.call(
          "agent_file_changes", ["workspaceId": .string(owner), "taskId": .string(id)]
        ).list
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

          }
        }
      }
    }
  }
}
