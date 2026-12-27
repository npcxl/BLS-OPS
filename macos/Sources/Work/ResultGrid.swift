import SwiftUI
import UniformTypeIdentifiers

struct ResultTable: NSViewRepresentable {
  let result: QueryResult
  var activate: (([String]) -> Void)? = nil
  func makeCoordinator() -> DataSource { DataSource() }
  func makeNSView(context: Context) -> NSScrollView {
    let table = GridView()
    let source = context.coordinator
    table.setAccessibilityLabel("查询结果")
    table.allowsMultipleSelection = true
    table.target = source
    table.doubleAction = #selector(DataSource.openRow)
    table.copyRows = { [weak source] rows in source?.copyRows(rows) }
    let menu = NSMenu()
    menu.addItem(withTitle: "复制单元格", action: #selector(DataSource.copyCell), keyEquivalent: "")
      .target = source
    menu.addItem(withTitle: "复制整行", action: #selector(DataSource.copyRow), keyEquivalent: "")
      .target = source
    table.menu = menu
    source.table = table
    table.usesAlternatingRowBackgroundColors = true
    table.dataSource = context.coordinator
    table.delegate = context.coordinator
    let view = NSScrollView()
    view.documentView = table
    view.hasVerticalScroller = true
    view.hasHorizontalScroller = true
    return view
  }
  func updateNSView(_ view: NSScrollView, context: Context) {
    context.coordinator.activate = activate
    guard let table = view.documentView as? NSTableView, context.coordinator.result.id != result.id
    else { return }
    if context.coordinator.result.columns != result.columns {
      table.sortDescriptors = []
      for c in table.tableColumns { table.removeTableColumn(c) }
      for (i, title) in result.columns.enumerated() {
        let column = NSTableColumn(identifier: .init(String(i)))
        column.title = title
        column.width = 155
        column.sortDescriptorPrototype = NSSortDescriptor(key: String(i), ascending: true)
        table.addTableColumn(column)
      }
    }
    context.coordinator.result = result
    context.coordinator.sort(table)
  }
  @MainActor final class DataSource: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    var result = QueryResult()
    weak var table: NSTableView?
    var activate: (([String]) -> Void)?
    var order = [Int]()
    var job: Task<Void, Never>?
    @objc func openRow() {
      guard let n = table?.clickedRow, order.indices.contains(n) else { return }
      activate?(result.rows[order[n]])
    }
    @objc func copyCell() {
      guard let table, order.indices.contains(table.clickedRow),
        table.tableColumns.indices.contains(table.clickedColumn),
        let c = Int(table.tableColumns[table.clickedColumn].identifier.rawValue)
      else { return }
      let row = result.rows[order[table.clickedRow]]
      if row.indices.contains(c) { copyText(row[c]) }
    }
    @objc func copyRow() {
      guard let table, order.indices.contains(table.clickedRow) else { return }
      copyRows(IndexSet(integer: table.clickedRow))
    }
    func copyRows(_ rows: IndexSet) {
      let lines = rows.filter { order.indices.contains($0) }.map {
        result.rows[order[$0]].joined(separator: "\t")
      }
      if !lines.isEmpty { copyText(lines.joined(separator: "\n")) }
    }
    func tableView(
      _ tableView: NSTableView, sortDescriptorsDidChange oldDescriptors: [NSSortDescriptor]
    ) { sort(tableView) }
    func sort(_ table: NSTableView) {
      job?.cancel()
      order = Array(result.rows.indices)
      table.reloadData()
      guard let descriptor = table.sortDescriptors.first, let key = descriptor.key,
        let index = Int(key)
      else { return }
      let rows = result.rows
      let ascending = descriptor.ascending
      job = Task { [weak self, weak table] in
        let indexes = await Task.detached {
          let numeric = rows.allSatisfy { row in
            row.indices.contains(index) && Double(row[index])?.isFinite == true
          }
          return rows.indices.sorted { left, right in
            let a = rows[left].indices.contains(index) ? rows[left][index] : ""
            let b = rows[right].indices.contains(index) ? rows[right][index] : ""
            if numeric, let n = Double(a), let m = Double(b) {
              return ascending ? n < m : n > m
            }
            return a.localizedStandardCompare(b)
              == (ascending ? .orderedAscending : .orderedDescending)
          }
        }.value
        guard let self, let table, !Task.isCancelled else { return }
        order = indexes
        table.deselectAll(nil)
        table.reloadData()
      }
    }
    func numberOfRows(in tableView: NSTableView) -> Int { result.rows.count }
    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
      guard let column, let index = Int(column.identifier.rawValue),
        order.indices.contains(row), result.rows[order[row]].indices.contains(index)
      else { return nil }
      let field =
        tableView.makeView(withIdentifier: column.identifier, owner: self) as? NSTextField
        ?? NSTextField(labelWithString: "")
      field.identifier = column.identifier
      field.isSelectable = true
      field.lineBreakMode = .byTruncatingTail
      field.stringValue = result.rows[order[row]][index]
      field.toolTip = field.stringValue
      field.setAccessibilityLabel(column.title)
      return field
    }
  }
}
private final class GridView: NSTableView {
  var copyRows: ((IndexSet) -> Void)?
  @objc func copy(_ sender: Any?) { copyRows?(selectedRowIndexes) }
}

enum TableCSV {
  static func line(_ row: [String]) -> String {
    row.map { field in
      var cell = field
      if let first = field.trimmingCharacters(in: .whitespacesAndNewlines).first,
        "=+-@".contains(first), Double(field) == nil
      {
        cell = "'" + field
      }
      return "\"" + cell.replacingOccurrences(of: "\"", with: "\"\"") + "\""
    }.joined(separator: ",") + "\r\n"
  }
  static func export(_ result: QueryResult, to file: URL, progress: @Sendable (Int) async -> Void)
    async throws
  {
    let temp = file.deletingLastPathComponent().appending(path: "." + UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: temp) }
    try Data(("\u{FEFF}" + line(result.columns)).utf8).write(to: temp, options: .withoutOverwriting)
    let handle = try FileHandle(forWritingTo: temp)
    do {
      try handle.seekToEnd()
      for (i, row) in result.rows.enumerated() {
        try Task.checkCancellation()
        try handle.write(contentsOf: Data(line(row).utf8))
        if i % 500 == 0 { await progress(i + 1) }
      }
      try handle.close()
    } catch {
      try? handle.close()
      throw error
    }
    try Task.checkCancellation()
    if FileManager.default.fileExists(atPath: file.path) {
      _ = try FileManager.default.replaceItemAt(file, withItemAt: temp)
    } else {
      try FileManager.default.moveItem(at: temp, to: file)
    }
  }
}
struct CSVExportButton: View {
  let result: QueryResult
  @State private var job: Task<Void, Never>?
  @State private var count = 0
  @State private var total = 0
  @State private var issue: String?
  var body: some View {
    HStack {
      if job != nil {
        ProgressView(value: Double(count), total: Double(max(1, total))).frame(width: 68)
        Button("取消导出") { job?.cancel() }.workActionCursor()
      } else {
        Button("导出 CSV", systemImage: "square.and.arrow.up") { save() }.workActionCursor().disabled(
          result.columns.isEmpty)
      }
    }.controlSize(.small)
      .alert("导出失败", isPresented: Binding(get: { issue != nil }, set: { if !$0 { issue = nil } })) {
        Button("好") { issue = nil }
      } message: {
        Text(issue ?? "")
      }
  }
  func save() {
    let panel = NSSavePanel()
    panel.allowedContentTypes = [.commaSeparatedText]
    panel.nameFieldStringValue = "查询结果.csv"
    guard panel.runModal() == .OK, let url = panel.url else { return }
    total = result.rows.count
    count = 0
    job = Task {
      defer { job = nil }
      do {
        try await TableCSV.export(result, to: url) { n in await MainActor.run { self.count = n } }
        NSWorkspace.shared.activateFileViewerSelecting([url])
      } catch is CancellationError {} catch { issue = error.localizedDescription }
    }
  }
}
