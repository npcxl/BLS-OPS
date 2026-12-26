import SwiftUI

struct DatabaseDialog {
  var args: Args
  var round = 0
  var assistant = ""
}
struct DatabasePermissions: View {
  let store: Workspace
  let row: ExtremeWorkspace
  static let kinds = ["create", "change", "maintain", "delete"]
  nonisolated static let titles = [
    "create": "新增", "change": "修改", "maintain": "维护", "delete": "删除", "read": "读取",
  ]
  var grants: Set<String> { store.dbGrants[row.id] ?? [] }
  var body: some View {
    if let target = row.database,
      store.databaseList.first(where: { DatabaseTarget($0) == target })?["read_only"] == false,
      target.engine != "redis"
    {
      Menu {
        Text("仅本对话有效，每次执行前需确认")
        ForEach(Self.kinds, id: \.self) { kind in
          Toggle(
            Self.titles[kind] ?? kind,
            isOn: Binding(
              get: { grants.contains(kind) },
              set: { allowed in
                var next = grants
                if allowed { next.insert(kind) } else { next.remove(kind) }
                store.dbGrants[row.id] = next
              }))
        }
        Divider()
        Button("恢复只读") { store.dbGrants[row.id] = nil }
      } label: {
        HStack(spacing: 4) {
          Image(systemName: grants.isEmpty ? "lock.shield" : "hand.raised")
            .font(.system(size: 12))
            .foregroundStyle(grants.isEmpty ? Color.secondary : Color.orange)
          Text(grants.isEmpty ? "只读" : "单次审批")
            .font(.callout)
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
      .disabled(row.current?.active == true)
      .fixedSize()
    } else {
      Label("只读", systemImage: "lock.shield").font(.callout).foregroundStyle(.secondary)
    }
  }
}

extension QueryResult {
  // Keep the exact, bounded payload available for inspection before sending it.
  var sharedSample: JSON {
    let labels = columns.prefix(24).map { JSON.string(String($0.prefix(80))) }
    var remaining = 4800
    var values: [JSON] = []
    for row in rows.prefix(10) {
      let line = JSON.array(row.prefix(labels.count).map { .string(String($0.prefix(240))) })
      if line.serialized.count > remaining { break }
      remaining -= line.serialized.count
      values.append(line)
    }
    return .object([
      "columns": .array(labels), "sample": .array(values), "returned": .int(Int64(rows.count)),
      "note": .string(note),
    ])
  }
}
