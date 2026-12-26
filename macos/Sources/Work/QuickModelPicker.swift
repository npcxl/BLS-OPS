import SwiftUI

struct QuickModel: Identifiable {
  let provider, name, model: String
  let current: Bool
  var id: [String] { [provider, model] }
  static func options(_ sources: [ModelSource], active: String, model: String, query: String)
    -> [QuickModel]
  {
    let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
    return sources.flatMap { source -> [QuickModel] in
      let ids = source.id == active ? source.models : [source.configured]
      return ids.compactMap { id in
        guard !id.isEmpty,
          term.isEmpty || id.localizedCaseInsensitiveContains(term)
            || source.name.localizedCaseInsensitiveContains(term)
            || ModelDisplay.name(id).localizedCaseInsensitiveContains(term)
        else { return nil }
        return QuickModel(
          provider: source.id, name: source.name, model: id,
          current: source.id == active && id == model)
      }
    }
  }
}

struct QuickModelPicker: View {
  let store: Workspace
  let setup: (ProviderPreset) -> Void
  @State private var all = false
  @State private var query = ""
  @State private var index = 0
  @State private var searching = false
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    if all {
      ChatModelPicker(store: store, setup: setup)
    } else {
      let sources = ModelSource.sources(
        store.providers, category: 0, active: store.provider, model: store.model, free: [:])
      let items = QuickModel.options(
        sources, active: store.provider, model: store.model, query: query)
      VStack(spacing: 7) {
        WorkSearchField(
          "搜索模型", text: $query, focus: $searching,
          submit: { if items.indices.contains(index) { pick(items[index]) } },
          move: { direction in
            if !items.isEmpty { index = (index + direction + items.count) % items.count }
          }, cancel: { dismiss() }
        )
        .onChange(of: query) { _, _ in index = 0 }
        Divider()
        if items.isEmpty {
          Text("暂无匹配型号")
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, minHeight: 80)
        } else {
          ScrollViewReader { reader in
            List(
              selection: Binding<[String]?>(
                get: {
                  items.indices.contains(index) ? items[index].id : nil
                },
                set: { id in
                  if let id, let newIndex = items.firstIndex(where: { $0.id == id }) {
                    index = newIndex
                  }
                })
            ) {
              ForEach(Array(items.enumerated()), id: \.element.id) { i, opt in
                Button {
                  pick(opt)
                } label: {
                  HStack(spacing: 7) {
                    Text(ModelDisplay.name(opt.model)).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 6)
                    Text(opt.name).font(.callout).lineLimit(1).foregroundStyle(
                      .secondary)
                    if opt.current { Image(systemName: "checkmark").accessibilityLabel("当前模型") }
                  }.frame(minHeight: 28).contentShape(Rectangle())
                }.buttonStyle(.plain).accessibilityAddTraits(opt.current ? .isSelected : [])
                  .tag(opt.id).id(i).onHover { if $0 { index = i } }.help(opt.model)
              }
            }.listStyle(.plain).scrollContentBackground(.hidden).frame(
              height: CGFloat(min(10, items.count) * 36)
            )
            .onChange(of: index) { _, i in reader.scrollTo(i) }
            .onChange(of: query) { _, _ in reader.scrollTo(0) }
          }
        }
        Divider()
        Button {
          searching = false
          all = true
        } label: {
          HStack {
            Text("全部模型与配置…")
            Spacer()
            Image(systemName: "chevron.right").foregroundStyle(.secondary)
          }.padding(.horizontal, 7).frame(height: 25).contentShape(Rectangle())
        }.buttonStyle(.plain)
      }.padding(9).frame(width: 300).onAppear { searching = true }
        .onKeyPress(keys: [.upArrow, .downArrow], phases: [.down, .repeat]) { key in
          guard !items.isEmpty,
            (NSApp.keyWindow?.firstResponder as? NSTextView)?.hasMarkedText() != true
          else { return .ignored }
          index = (index + (key.key == .downArrow ? 1 : -1) + items.count) % items.count
          return .handled
        }
        .onKeyPress(.return, phases: .down) { event in
          guard event.modifiers.isEmpty,
            items.indices.contains(index),
            !(NSApp.keyWindow?.firstResponder is NSTextView)
          else { return .ignored }
          pick(items[index])
          return .handled
        }
        .onExitCommand {
          if !query.isEmpty {
            query = ""
            searching = true
          } else {
            dismiss()
          }
        }
    }
  }

  func pick(_ item: QuickModel) {
    guard store.providers.contains(where: { $0.id == item.provider && $0.enabled }) else { return }
    store.provider = item.provider
    store.model = item.model
    store.saveChoice()
    let owner = store.selected
    dismiss()
    Task {
      await Task.yield()
      if store.selected == owner { store.focusInput() }
    }
  }
}
