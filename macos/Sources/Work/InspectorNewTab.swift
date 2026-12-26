import SwiftUI

struct InspectorNewTab: View {
  @Bindable var store: Workspace
  let instance: InspectorInstance
  @State private var query = ""
  @State private var editing = false
  @State private var failed = false
  @FocusState private var searchFocus: Bool
  @AppStorage("work.inspectorFavorites") private var savedFavorites = "sidechat,terminal,files,browser"

  private static let defaultFavorites = ["sidechat", "terminal", "files", "browser"]

  private var allowedTools: [InspectorTab] {
    if store.chat?.database != nil {
      return [.database, .sidechat, .browser]
    }
    return [.sidechat, .terminal, .files, .browser, .services, .logs, .changes, .plan, .database]
  }

  private var pinnedKeys: [String] {
    let raw = savedFavorites.split(separator: ",").map(String.init).filter { !$0.isEmpty }
    return raw.isEmpty ? Self.defaultFavorites : raw
  }

  private func key(for tab: InspectorTab) -> String {
    switch tab {
    case .sidechat: "sidechat"
    case .terminal: "terminal"
    case .files: "files"
    case .browser: "browser"
    case .services: "services"
    case .logs: "logs"
    case .changes: "changes"
    case .plan: "plan"
    case .database: "database"
    case .newTab: "newtab"
    }
  }

  private func togglePinned(_ tab: InspectorTab) {
    let k = key(for: tab)
    var list = pinnedKeys
    if let i = list.firstIndex(of: k) {
      if list.count > 1 { list.remove(at: i) }
    } else {
      list.append(k)
    }
    savedFavorites = list.joined(separator: ",")
  }

  private var trimmed: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

  private var parsedURL: URL? {
    guard trimmed.lowercased().hasPrefix("http://") || trimmed.lowercased().hasPrefix("https://"),
      let u = URL(string: trimmed), u.host != nil, u.user == nil, u.password == nil
    else { return nil }
    return u
  }

  private var parsedPath: String? {
    guard trimmed.hasPrefix("/"), !trimmed.hasPrefix("//"),
      !trimmed.contains(where: { $0.isNewline || $0.asciiValue == 0 })
    else { return nil }
    return trimmed
  }

  private var matchingTools: [InspectorTab] {
    let needle = trimmed.lowercased()
    var items = allowedTools.filter {
      needle.isEmpty || $0.rawValue.localizedCaseInsensitiveContains(needle)
        || key(for: $0).contains(needle)
    }
    if !editing && needle.isEmpty {
      let rank: (InspectorTab) -> Int = { tab in
        pinnedKeys.firstIndex(of: key(for: tab)) ?? pinnedKeys.count
      }
      items.sort { rank($0) < rank($1) }
    }
    return items
  }

  private var featuredTools: [InspectorTab] {
    let pinned = Set(pinnedKeys)
    return matchingTools.filter { editing || !trimmed.isEmpty ? true : pinned.contains(key(for: $0)) }
  }

  private var secondaryTools: [InspectorTab] {
    guard !editing && trimmed.isEmpty else { return [] }
    let pinned = Set(pinnedKeys)
    return matchingTools.filter { !pinned.contains(key(for: $0)) }
  }

  private var matchingUploads: [URL] {
    guard !trimmed.isEmpty, let urls = store.uploads[store.selected]?.urls else { return [] }
    return urls.filter { $0.lastPathComponent.localizedCaseInsensitiveContains(trimmed) }
  }

  var body: some View {
    GeometryReader { proxy in
      let compact = proxy.size.width < 390
      ScrollView {
        VStack(alignment: .leading, spacing: 22) {
          Spacer(minLength: max(18, (proxy.size.height - 340) * 0.35))

          // Prominent pill search / omnibar (matching Image 2)
          HStack(spacing: 9) {
            Image(systemName: "magnifyingglass")
              .foregroundStyle(.secondary)
              .font(.system(size: 14))
            TextField("搜索文件、工具或输入 URL", text: $query)
              .textFieldStyle(.plain)
              .multilineTextAlignment(.leading)
              .frame(maxWidth: .infinity, alignment: .leading)
              .font(.body)
              .focused($searchFocus)
              .disabled(editing)
              .onSubmit { submit() }
            if !query.isEmpty {
              Button("清空", systemImage: "xmark.circle.fill") {
                query = ""
                failed = false
                searchFocus = true
              }
              .labelStyle(.iconOnly)
              .buttonStyle(.borderless)
              .foregroundStyle(.secondary)
            }
          }
          .padding(.horizontal, 14)
          .frame(height: 40)
          .background(
            Capsule()
              .fill(Color(nsColor: .controlBackgroundColor).opacity(0.85))
              .shadow(color: Color.black.opacity(0.06), radius: 6, y: 2)
          )
          .overlay(
            Capsule()
              .stroke(
                searchFocus ? Color.accentColor.opacity(0.5) : Color.primary.opacity(0.11),
                lineWidth: 1)
          )
          .onExitCommand {
            if !query.isEmpty {
              query = ""
              failed = false
            } else if editing {
              editing = false
            }
          }

          if parsedURL != nil || parsedPath != nil {
            addressActionButton
          } else {
            toolsSection(compact: compact)
            if !matchingUploads.isEmpty {
              uploadsSection
            }
            if matchingTools.isEmpty && matchingUploads.isEmpty {
              Text("未找到匹配工具或文件。可输入以 / 开头的远程路径，或 http(s):// 网址。")
                .font(.callout)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .center)
                .padding(.top, 8)
            }
          }

          if failed {
            WorkIssue("无法打开该路径，请检查服务器连接和路径格式。")
          }

          Spacer(minLength: 24)
        }
        .frame(maxWidth: 460)
        .frame(maxWidth: .infinity, minHeight: proxy.size.height)
        .padding(.horizontal, 20)
      }
    }
    .onAppear { searchFocus = true }
  }

  @ViewBuilder private var addressActionButton: some View {
    Button {
      visitAddress()
    } label: {
      HStack(spacing: 10) {
        Image(systemName: parsedURL != nil ? "globe" : "folder")
          .font(.system(size: 15))
        VStack(alignment: .leading, spacing: 2) {
          Text(
            parsedURL != nil
              ? "在内置浏览器打开"
              : store.session == nil ? "请先连接服务器再打开路径" : "打开远程目录"
          )
          .font(.callout.weight(.medium))
          Text(parsedURL?.host ?? parsedPath ?? "")
            .font(.caption.monospaced())
            .foregroundStyle(.secondary)
            .lineLimit(1)
            .truncationMode(.middle)
        }
        Spacer()
        Image(systemName: "arrow.up.right")
          .foregroundStyle(.secondary)
      }
      .padding(12)
      .frame(maxWidth: .infinity, alignment: .leading)
      .background(
        RoundedRectangle(cornerRadius: 12)
          .fill(Color.primary.opacity(0.045))
      )
      .overlay(
        RoundedRectangle(cornerRadius: 12)
          .stroke(Color.primary.opacity(0.08), lineWidth: 1)
      )
    }
    .buttonStyle(.plain)
    .disabled(parsedPath != nil && store.session == nil)
  }

  @ViewBuilder private func toolsSection(compact: Bool) -> some View {
    if !matchingTools.isEmpty {
      VStack(alignment: .leading, spacing: 12) {
        HStack {
          Text(editing ? "选择常用入口" : "打开")
            .font(.callout.weight(.medium))
            .foregroundStyle(.secondary)
          Spacer()
          if trimmed.isEmpty {
            if editing {
              Button("恢复默认") { savedFavorites = Self.defaultFavorites.joined(separator: ",") }
                .buttonStyle(.borderless)
                .font(.caption)
              Button("完成") { editing = false }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
            } else {
              Button("自定义常用入口", systemImage: "ellipsis") {
                query = ""
                editing = true
              }
              .labelStyle(.iconOnly)
              .buttonStyle(.borderless)
              .foregroundStyle(.secondary)
              .help("自定义常用入口")
            }
          }
        }

        let columns = Array(
          repeating: GridItem(.flexible(), spacing: 10),
          count: compact ? 2 : min(4, max(2, featuredTools.count)))
        LazyVGrid(columns: columns, spacing: 10) {
          ForEach(featuredTools) { tab in
            let pinned = pinnedKeys.contains(key(for: tab))
            Button {
              if editing { togglePinned(tab) } else { open(tab) }
            } label: {
              VStack(alignment: .leading, spacing: 10) {
                HStack {
                  Image(systemName: tab.symbol)
                    .font(.system(size: 16, weight: .medium))
                    .foregroundStyle(.primary)
                  Spacer()
                  if editing && pinned {
                    Image(systemName: "checkmark.circle.fill")
                      .foregroundStyle(.tint)
                      .font(.system(size: 13))
                  }
                }
                Text(tab.rawValue)
                  .font(.callout.weight(.medium))
                  .foregroundStyle(.primary)
                  .lineLimit(1)
              }
              .padding(.horizontal, 12)
              .padding(.vertical, 12)
              .frame(maxWidth: .infinity, minHeight: 74, alignment: .topLeading)
              .background(
                RoundedRectangle(cornerRadius: 12)
                  .fill(
                    editing && pinned
                      ? Color.accentColor.opacity(0.10) : Color.primary.opacity(0.045))
              )
              .overlay(
                RoundedRectangle(cornerRadius: 12)
                  .stroke(
                    editing && pinned ? Color.accentColor.opacity(0.35) : Color.clear, lineWidth: 1)
              )
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
          }
        }

        if !secondaryTools.isEmpty {
          LazyVGrid(
            columns: [GridItem(.adaptive(minimum: 110), spacing: 8)],
            spacing: 8
          ) {
            ForEach(secondaryTools) { tab in
              Button {
                open(tab)
              } label: {
                HStack(spacing: 6) {
                  Image(systemName: tab.symbol)
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                  Text(tab.rawValue)
                    .font(.caption.weight(.medium))
                    .lineLimit(1)
                  Spacer(minLength: 0)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                .background(
                  RoundedRectangle(cornerRadius: 8)
                    .fill(Color.primary.opacity(0.03))
                )
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
            }
          }
          .padding(.top, 2)
        }
      }
    }
  }

  @ViewBuilder private var uploadsSection: some View {
    VStack(alignment: .leading, spacing: 6) {
      Text("已上传文件").font(.caption).foregroundStyle(.secondary)
      ForEach(matchingUploads, id: \.self) { url in
        Button {
          NSWorkspace.shared.activateFileViewerSelecting([url])
        } label: {
          HStack(spacing: 8) {
            Image(nsImage: NSWorkspace.shared.icon(forFile: url.path))
              .resizable()
              .frame(width: 16, height: 16)
            Text(url.lastPathComponent).lineLimit(1)
            Spacer()
          }
          .padding(.horizontal, 8)
          .padding(.vertical, 5)
          .background(RoundedRectangle(cornerRadius: 7).fill(Color.primary.opacity(0.04)))
        }
        .buttonStyle(.plain)
      }
    }
  }

  private func open(_ tab: InspectorTab) {
    store.replacePane(instance, with: tab)
  }

  private func visitAddress() {
    failed = false
    if let url = parsedURL {
      let target = InspectorInstance(.browser, instance: UUID())
      var list = store.paneOrder[store.selected] ?? []
      if let i = list.firstIndex(of: instance) { list[i] = target } else { list.append(target) }
      store.paneOrder[store.selected] = list
      store.paneRecent[store.selected]?.removeAll { $0 == instance }
      store.browserURLs[target.scope(store.selected)] = url
      store.selectPane(target)
    } else if let path = parsedPath, let session = store.session {
      store.remoteFolder = (session, path)
      open(.files)
    } else {
      failed = true
    }
  }

  private func submit() {
    guard !trimmed.isEmpty, !editing else { return }
    if parsedURL != nil || parsedPath != nil {
      visitAddress()
    } else if let first = matchingTools.first {
      open(first)
    } else if let file = matchingUploads.first {
      NSWorkspace.shared.activateFileViewerSelecting([file])
    }
  }
}
