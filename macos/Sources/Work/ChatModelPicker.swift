import SwiftUI

struct ModelSource: Identifiable {
  var id, name, icon, url, configured: String
  var models: [String]
  var preset: ProviderPreset?
  static func preset(for url: String) -> ProviderPreset? {
    guard let host = URL(string: url)?.host?.lowercased() else { return nil }
    return ProviderPreset.all.first { URL(string: $0.url)?.host?.lowercased() == host }
  }
  static func sources(
    _ providers: [Provider], category: Int, active: String, model: String,
    free: [String: [String]]
  ) -> [Self] {
    let enabled = providers.filter(\.enabled)
    var rows = [Self]()
    if category != 1 {
      for provider in enabled {
        let template = preset(for: provider.base_url)
        let models: [String]
        if category == 2 {
          guard let template, let verified = free[template.id], !verified.isEmpty else { continue }
          models = verified
        } else {
          let catalog = provider.model_ids ?? []
          let current = provider.id == active ? model : provider.model
          models = [current, provider.model] + (catalog.isEmpty ? template?.models ?? [] : catalog)
        }
        var seen = Set<String>()
        let row = Self(
          id: provider.id, name: provider.name, icon: template?.icon ?? "", url: provider.base_url,
          configured: provider.model,
          models: models.filter { !$0.isEmpty && seen.insert($0).inserted })
        if row.id == active { rows.insert(row, at: 0) } else { rows.append(row) }
      }
    }
    if category != 0 {
      let existing = Set(enabled.compactMap { preset(for: $0.base_url)?.id })
      for item in ProviderPreset.all where !existing.contains(item.id) {
        let models = category == 2 ? free[item.id] ?? [] : item.models
        guard let first = models.first else { continue }
        rows.append(
          Self(
            id: "catalog:" + item.id, name: item.name, icon: item.icon, url: item.url,
            configured: first, models: models, preset: item))
      }
    }
    return rows
  }
  func matches(_ search: String) -> Bool {
    let needle = search.trimmingCharacters(in: .whitespacesAndNewlines)
    return needle.isEmpty
      || ([name, url, preset?.keywords ?? ""] + models).contains {
        $0.localizedCaseInsensitiveContains(needle)
      }
  }
}

struct ChatModelPicker: View {
  let store: Workspace
  let setup: (ProviderPreset) -> Void
  @State private var category: Int
  @State private var query = ""
  @State private var search = ""
  @State private var selected: String?
  @State private var free = [String: [String]]()
  @State private var busy = false
  @State private var message = ""
  @State private var hover: Task<Void, Never>?
  @Environment(\.dismiss) var dismiss
  @FocusState private var focus: String?
  init(store: Workspace, setup: @escaping (ProviderPreset) -> Void) {
    self.store = store
    self.setup = setup
    _category = State(initialValue: store.providers.contains(where: \.enabled) ? 0 : 1)
  }
  func sources(_ index: Int) -> [ModelSource] {
    ModelSource.sources(
      store.providers, category: index, active: store.provider, model: store.model, free: free)
  }
  var body: some View {
    let sources = sources(category).filter { $0.matches(query) }
    let selectedRow = sources.first { $0.id == selected } ?? sources.first
    VStack(spacing: 12) {
      Picker("服务商", selection: $category) {
        Text("已接入  \(store.providers.filter(\.enabled).count)").tag(0)
        Text("预设  \(self.sources(1).count)").tag(1)
        Text("当前免费  \(free.values.reduce(0){$0+$1.count})").tag(2)
      }.pickerStyle(.menu).fixedSize().frame(maxWidth: .infinity, alignment: .leading)
        .onChange(of: category) { _, _ in
          hover?.cancel()
          selected = nil
          query = ""
          search = ""
          message = ""
        }
      HStack(spacing: 14) {
        VStack(alignment: .leading, spacing: 10) {
          WorkSearchField(
            "搜索服务商或型号", text: $query,
            focus: Binding(
              get: { focus == "sources" },
              set: { active in
                if active { focus = "sources" } else if focus == "sources" { focus = nil }
              }))
          List(
            selection: Binding<String?>(
              get: { selectedRow?.id },
              set: { id in
                if let id {
                  hover?.cancel()
                  selected = id
                }
              })
          ) {
            ForEach(sources) { source in
              HStack(spacing: 9) {
                ProviderBadge(icon: source.icon)
                VStack(alignment: .leading, spacing: 3) {
                  Text(source.name).lineLimit(1)
                  if source.preset == nil {
                    Text(
                      ModelDisplay.name(
                        source.id == store.provider ? store.model : source.configured)
                    )
                    .font(.caption).lineLimit(1).foregroundStyle(.secondary)
                  }
                }
                Spacer()
              }.frame(minHeight: 38).tag(source.id)
                .onHover { inside in
                  hover?.cancel()
                  if inside {
                    hover = Task {
                      try? await Task.sleep(for: .milliseconds(160))
                      if !Task.isCancelled { selected = source.id }
                    }
                  }
                }
                .onKeyPress(.rightArrow) {
                  selected = source.id
                  focus = "models"
                  return .handled
                }
            }
          }.listStyle(.plain).overlay {
            if sources.isEmpty {
              VStack(spacing: 8) {
                Text(
                  !query.isEmpty
                    ? "暂无匹配型号"
                    : category == 0
                      ? "还没有模型" : category == 1 ? "预设服务商均已接入" : busy ? "正在核价…" : "暂无已核实的免费型号"
                )
                .foregroundStyle(.secondary).multilineTextAlignment(.center)
                if category == 0 && query.isEmpty { Button("浏览预设") { category = 1 } }
              }
            }
          }
        }.frame(width: 225)
        Divider()
        if let source = selectedRow {
          models(source).id(source.id).frame(maxWidth: .infinity, alignment: .topLeading)
        } else {
          Spacer()
        }
      }
      .onChange(of: selectedRow?.id) { _, _ in
        search = ""
        if category != 2 { message = "" }
      }
      if category == 2 {
        HStack {
          Text(message.isEmpty ? "免费型号可能限流，请确认服务商的数据使用规则。" : message).font(.caption)
            .foregroundStyle(.secondary)
          Spacer()
          Button("刷新免费模型") { Task { await loadFree() } }.disabled(busy)
        }
      }
      Divider()
      HStack {
        Button {
          dismiss()
          store.openSettings(.models)
        } label: {
          Label("管理模型", systemImage: "gearshape")
        }
        Spacer()
      }
    }.padding(16).frame(width: 680, height: 460)
      .task(id: category) { if category == 2 && free.isEmpty { await loadFree() } }
      .onExitCommand {
        if selected != nil || focus == "models" {
          selected = nil
          focus = "sources"
          search = ""
        } else {
          dismiss()
        }
      }.onDisappear { hover?.cancel() }
  }

  func models(_ source: ModelSource) -> some View {
    let needle = search.trimmingCharacters(in: .whitespacesAndNewlines)
    let choices = source.models.filter {
      needle.isEmpty || $0.localizedCaseInsensitiveContains(needle)
    }
    let catalogOnly = category != 0
    return VStack(alignment: .leading, spacing: 10) {
      HStack {
        ProviderBadge(icon: source.icon, size: 26)
        Text(source.name).font(.headline)
        Spacer()
        if source.preset != nil {
          Button("配置 API Key") { pick(source, source.configured) }
        } else if category == 2 {
          Text("已接入").foregroundStyle(.secondary)
        } else {
          Button("刷新模型") { Task { await reload(source) } }.disabled(busy)
        }
      }
      TextField(catalogOnly ? "搜索模型" : "搜索或输入模型 ID", text: $search)
        .textFieldStyle(.roundedBorder)
        .multilineTextAlignment(.leading)
        .focused($focus, equals: "models")
        .onSubmit {
          guard !needle.isEmpty else { return }
          if choices.contains(needle) || (choices.isEmpty && !catalogOnly) {
            pick(source, needle)
          } else if choices.count == 1 {
            pick(source, choices[0])
          }
        }
      if busy { ProgressView().controlSize(.small) }
      if !message.isEmpty && category != 2 {
        Text(message)
          .font(.caption)
          .foregroundStyle(message.hasPrefix("已获取") ? Color.secondary : Color.orange)
          .textSelection(.enabled)
      }
      ScrollView {
        LazyVStack(spacing: 2) {
          ForEach(choices, id: \.self) { model in
            let current = store.provider == source.id && store.model == model
            Button {
              pick(source, model)
            } label: {
              HStack(spacing: 9) {
                ProviderBadge(icon: source.icon)
                Text(ModelDisplay.name(model)).lineLimit(1).truncationMode(.middle)
                Spacer()
                if category == 2 {
                  Text("免费").font(.caption)
                } else if source.configured == model {
                  Text(source.preset == nil ? "配置默认" : "推荐").font(.caption).foregroundStyle(
                    .secondary)
                }
                if current { Image(systemName: "checkmark").foregroundStyle(.tint) }
              }
              .padding(.horizontal, 8)
              .frame(height: 36)
            }
            .buttonStyle(
              WorkHoverCardButtonStyle(
                cornerRadius: 8, fillOpacity: current ? 0.09 : 0, hoverFillOpacity: 0.06,
                borderOpacity: 0, hoverBorderOpacity: 0, selected: current))
            .accessibilityAddTraits(current ? .isSelected : [])
            .help(model)
            .onKeyPress(.leftArrow) {
              selected = nil
              focus = "sources"
              return .handled
            }
          }
        }
      }.overlay {
        if choices.isEmpty {
          if !catalogOnly && !needle.isEmpty {
            Button("使用 \(needle)") { pick(source, needle) }
          } else {
            Text("暂无匹配型号").foregroundStyle(.secondary)
          }
        }
      }
    }
  }
  func pick(_ source: ModelSource, _ id: String) {
    guard !id.isEmpty else { return }
    if var preset = source.preset {
      preset.models = [id] + source.models.filter { $0 != id }
      setup(preset)
    } else if store.providers.contains(where: { $0.enabled && $0.id == source.id }) {
      if let provider = store.providers.first(where: { $0.id == source.id }),
        let budgets = provider.context_budgets
      {
        store.budget = ContextBudget.match(store.budget, in: ContextBudget.options(budgets))
      }
      store.provider = source.id
      store.model = id
      store.saveChoice()
      dismiss()
    }
  }
  func reload(_ source: ModelSource) async {
    guard !busy, source.preset == nil else { return }
    busy = true
    defer { busy = false }
    do {
      let values = try await store.runtime.call(
        "ai_provider_models",
        [
          "id": .string(source.id), "baseUrl": .string(source.url), "apiKey": "",
          "allowInsecureHttp": false,
        ])
      try await store.refresh()
      message = "已获取 \(values.list.count) 个模型"
    } catch { message = error.localizedDescription }
  }
  func loadFree() async {
    guard !busy else { return }
    busy = true
    defer { busy = false }
    message = ""
    for id in ["openrouter", "opencode"] {
      guard !Task.isCancelled else { return }
      do {
        let values = try await store.runtime.call("ai_free_models", ["source": .string(id)])
        var seen = Set<String>()
        free[id] = values.list.map(\.text).filter { !$0.isEmpty && seen.insert($0).inserted }
      } catch {
        free[id] = nil
        message = "部分价格未核实"
      }
    }
  }
}
