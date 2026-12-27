import SwiftUI

// Only decode complete lines. A UTF-8 scalar, CRLF or a single line can span callbacks.
struct WorkLogBuffer {
  private(set) var lines = [String]()
  private var partial = Data()
  private(set) var dropped = 0
  private var bytes = 0
  private var skipping = false
  static let limit = 5000
  static let budget = 8 * 1024 * 1024

  @discardableResult mutating func append(_ data: Data, finish: Bool = false) -> Int {
    var added = 0
    func emit(_ payload: Data) -> String {
      String(decoding: payload.last == 13 ? payload.dropLast() : payload, as: UTF8.self)
    }
    var start = data.startIndex
    func storeLine(_ value: String) -> Int { value.utf8.count }
    for i in data.indices where data[i] == 10 {
      if !skipping && partial.count + (i - start) <= Self.budget {
        partial.append(data[start..<i])
        let value = emit(partial)
        lines.append(value)
        bytes += storeLine(value)
        added += 1
      } else {
        dropped += 1
      }
      partial.removeAll()
      skipping = false
      start = i + 1
    }
    if !skipping {
      if partial.count + (data.endIndex - start) > Self.budget {
        partial.removeAll()
        skipping = true
      } else {
        partial.append(data[start...])
      }
    }
    if finish && (!partial.isEmpty || skipping) {
      added += append(Data([10]))
    }
    var skip = 0
    while lines.count - skip > Self.limit || bytes > Self.budget {
      bytes -= lines[skip].utf8.count
      skip += 1
    }
    if skip > 0 {
      lines.removeFirst(skip)
      dropped += skip
    }
    return added
  }
  func visible(_ query: String) -> String {
    let needle = query.trimmingCharacters(in: .whitespacesAndNewlines)
    return lines.suffix(2000).filter {
      needle.isEmpty || $0.localizedCaseInsensitiveContains(needle)
    }
    .joined(separator: "\n")
  }
}

struct LogChoice: Identifiable, Equatable, Sendable {
  let kind: String
  let target: String
  var namespace: String?
  var description = ""
  var id: String { kind + ":" + (namespace ?? "") + ":" + target }
  var label: String { namespace.map { $0 + "/" + target } ?? target }
  var category: String {
    switch kind {
    case "docker": "Docker"
    case "journal": "systemd"
    case "k8s": "Pod"
    default: "文件"
    }
  }
  var source: JSON {
    let field =
      ["file": "path", "journal": "unit", "docker": "container", "k8s": "pod"][kind] ?? "path"
    var args: Args = ["kind": .string(kind), "label": .string(label), field: .string(target)]
    if kind == "k8s", let namespace { args["namespace"] = .string(namespace) }
    return .object(args)
  }
  static func units(_ result: JSON) -> [Self] {
    result.list.compactMap {
      guard $0["active"].text == "active", !$0["unit"].text.isEmpty else { return nil }
      return Self(kind: "journal", target: $0["unit"].text, description: $0["description"].text)
    }
  }
  static func containers(_ result: JSON) -> [Self] {
    result["containers"].list.compactMap {
      guard !$0["name"].text.isEmpty else { return nil }
      return Self(kind: "docker", target: $0["name"].text, description: $0["state"].text)
    }
  }
  static let discover = """
    echo '##files'; ls -1 /var/log/nginx/*.log /var/log/apache2/*.log /var/log/httpd/*.log /var/log/*.log 2>/dev/null | head -40; \
    echo '##k8s'; command -v kubectl >/dev/null 2>&1 && kubectl get pods --no-headers 2>/dev/null | awk '{print $1}' | head -30
    """
  static func extra(_ output: String) -> [Self] {
    var section = ""
    var found = [Self]()
    var seen = Set<String>()
    for part in output.split(whereSeparator: \.isNewline) {
      let value = part.trimmingCharacters(in: .whitespaces)
      if value.hasPrefix("##") {
        section = value
        continue
      }
      guard
        (section == "##files" && value.hasPrefix("/"))
          || (section == "##k8s"
            && value.range(of: #"^[a-z0-9][a-z0-9.-]*$"#, options: .regularExpression) != nil)
      else { continue }
      let item = Self(kind: section == "##files" ? "file" : "k8s", target: value)
      if seen.insert(item.id).inserted { found.append(item) }
    }
    return found
  }
}

@MainActor @Observable final class LogSession {
  enum Phase: Equatable {
    case connecting, live, stopped
    case error(String)
  }
  let runtime: OpsRuntime
  let server, session: String
  var sourceID: UUID?
  private(set) var chosen: LogChoice?
  private(set) var streamID = ""
  private(set) var phase: Phase = .stopped
  private(set) var buffer = WorkLogBuffer()
  private(set) var paused = false
  private(set) var unseen = 0
  private var frozen: WorkLogBuffer?
  var query = ""
  var choosing = false
  var followRevision = 0
  @ObservationIgnored var reader: Task<Void, Never>?
  @ObservationIgnored weak var document: NSTextView?
  init(_ store: Workspace, _ session: String) {
    runtime = store.runtime
    server = store.server?.id ?? ""
    self.session = session
  }
  var text: String { (frozen ?? buffer).visible(query) }
  var copyValue: String {
    if let document, document.selectedRange().length > 0 {
      return (document.string as NSString).substring(with: document.selectedRange())
    }
    return text
  }
  func togglePause() {
    paused.toggle()
    frozen = paused ? buffer : nil
    if !paused { followRevision += 1 }
    unseen = 0
  }
  func clear() {
    buffer = WorkLogBuffer()
    frozen = paused ? buffer : nil
    unseen = 0
  }
  func receive(_ data: Data, finish: Bool = false) {
    let count = buffer.append(data, finish: finish)
    if paused { unseen += count }
  }
  func start(_ input: LogChoice) {
    guard !input.target.isEmpty, !server.isEmpty else { return }
    stop()
    chosen = input
    choosing = false
    query = ""
    paused = false
    clear()
    let id = UUID().uuidString
    let stream = runtime.bus.stream()
    streamID = id
    phase = .connecting
    let payload: JSON = .object([
      "streamId": .string(id), "sessionId": .string(session),
      "server": .string(server), "source": input.source,
    ])
    reader = Task { [weak self, runtime] in
      do {
        try await runtime.call("extreme_log_start", ["request": payload])
        guard !Task.isCancelled, self?.streamID == id else {
          _ = try? await runtime.call("extreme_log_stop", ["streamId": .string(id)])
          return
        }
        for await event in stream {
          guard !Task.isCancelled, let self, self.accept(event, for: id) else { return }
        }
      } catch {
        guard !Task.isCancelled, self?.streamID == id else { return }
        self?.phase = .error(error.localizedDescription)
        self?.streamID = ""
      }
    }
  }
  func accept(_ event: OpsEvent, for id: String) -> Bool {
    guard !id.isEmpty, id == streamID else { return false }
    switch event {
    case .bytes(let key, let data) where key == id:
      phase = .live
      receive(data)
    case .named("extreme-log", let payload) where payload["streamId"].text == id:
      let info = payload["event"]
      switch info["kind"].text {
      case "started": phase = .live
      case "line":
        phase = .live
        receive(Data(info["text"].text.utf8))
      case "closed", "error":
        receive(Data(), finish: true)
        let reason = info["error"].text
        phase =
          info["kind"].text == "closed" ? .stopped : .error(reason.isEmpty ? "日志连接已中断" : reason)
        streamID = ""
        return false
      default: break
      }
    default: break
    }
    return true
  }
  func stop() {
    reader?.cancel()
    reader = nil
    let old = streamID
    streamID = ""
    phase = .stopped
    if !old.isEmpty {
      receive(Data(), finish: true)
      Task { [runtime] in
        _ = try? await runtime.call("extreme_log_stop", ["streamId": .string(old)])
      }
    }
  }
}

struct Logs: View {
  let store: Workspace
  let session: String
  let scope: String
  @Bindable var log: LogSession
  init(store: Workspace, session: String, scope: String) {
    self.store = store
    self.session = session
    self.scope = scope
    if let current = store.logSessions[scope], current.session == session {
      log = current
    } else {
      store.logSessions[scope]?.stop()
      let item = LogSession(store, session)
      store.logSessions[scope] = item
      log = item
    }
  }
  var body: some View {
    VStack(spacing: 8) {
      if let source = log.chosen, !log.choosing {
        HStack(spacing: 4) {
          Text(source.label).lineLimit(1).truncationMode(.middle).help(source.label)
          Spacer(minLength: 0)
          Button("切换日志来源", systemImage: "arrow.left.arrow.right") { log.choosing = true }
            .help("切换日志来源")
          Button("复制日志", systemImage: "doc.on.doc") { store.copyInChat(log.copyValue) }
            .disabled(log.text.isEmpty).help("复制选区或过滤后的日志")
          Button("引用到对话", systemImage: "text.quote") {
            store.reference(TextReference(kind: "命令输出", text: String(log.copyValue.suffix(6000))))
          }.disabled(log.text.isEmpty || store.chat == nil).help("引用到对话")
          Button(log.paused ? "继续跟随" : "暂停滚动", systemImage: log.paused ? "play" : "pause") {
            log.togglePause()
          }.help(log.paused ? "继续跟随" : "暂停滚动")
          Button("停止监听", systemImage: "stop") { log.stop() }
            .disabled(log.streamID.isEmpty).help("停止监听")
          Button("清空", systemImage: "trash") { log.clear() }.help("清空已加载日志")
        }.labelStyle(.iconOnly).buttonStyle(.borderless)
        HStack {
          WorkSearchField("过滤日志…", text: $log.query)
          if log.paused {
            Text("已暂停，新增 \(log.unseen) 行").font(.callout).monospacedDigit()
          }
        }
        if case .error(let message) = log.phase {
          HStack {
            WorkIssue(message)
            Button("关闭这条日志") { log.stop() }
          }
        }
        LogTextView(log: log, text: log.text, revision: log.followRevision).overlay {
          if log.text.isEmpty {
            Text(log.phase == .connecting ? "正在连接日志…" : log.query.isEmpty ? "还没有日志" : "没有匹配的日志")
              .foregroundStyle(.secondary).allowsHitTesting(false)
          }
        }
        if log.buffer.dropped > 0 {
          Text("已丢弃 \(log.buffer.dropped) 行，仅显示最近 2000 行").font(.callout).foregroundStyle(
            .secondary)
        }
        if log.streamID.isEmpty {
          HStack {
            if log.phase == .stopped { Text("已停止监听").foregroundStyle(.secondary) }
            Spacer()
            Button("重新开始监听") { log.start(source) }
          }
        }
      } else {
        LogSourcePicker(log: log)
      }
    }.padding(12).onAppear {
      if scope == store.selected, let source = store.serviceLog, source.session == session,
        source.id != log.sourceID
      {
        log.sourceID = source.id
        log.start(LogChoice(kind: source.kind, target: source.target, namespace: source.namespace))
      }
    }
  }
}

private struct LogSourcePicker: View {
  @Bindable var log: LogSession
  @State private var query = ""
  @State private var units = [LogChoice]()
  @State private var docker = [LogChoice]()
  @State private var other = [LogChoice]()
  @State private var pending = 0
  @State private var generation = UUID()
  @State private var failures = [String]()
  @State private var kind = "file"
  @State private var target = ""
  @State private var manual = false

  private var choices: [LogChoice] {
    let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
    return (docker + units + other).filter {
      term.isEmpty
        || ($0.category + " " + $0.label + " " + $0.description).localizedCaseInsensitiveContains(
          term)
    }
  }
  var body: some View {
    HStack {
      WorkSearchField("筛选日志来源", text: $query, cancel: { log.choosing = false })
      if log.chosen != nil { Button("取消") { log.choosing = false }.keyboardShortcut(.cancelAction) }
      Button("刷新", systemImage: "arrow.clockwise") { generation = UUID() }.labelStyle(.iconOnly)
        .help("刷新来源")
    }
    List {
      ForEach(choices) { item in
        Button {
          log.start(item)
        } label: {
          HStack {
            VStack(alignment: .leading) {
              Text(item.label).lineLimit(1).truncationMode(.middle)
              if !item.description.isEmpty {
                Text(item.description).font(.callout).foregroundStyle(.secondary).lineLimit(1)
              }
            }
            Spacer()
            Text(item.category).foregroundStyle(.secondary)
          }.contentShape(Rectangle())
        }.buttonStyle(.plain).help(item.label)
      }
      if pending > 0 { ProgressView().controlSize(.small) }
      if pending == 0 && choices.isEmpty {
        Text(query.isEmpty ? "未发现日志来源，可手动输入" : "没有匹配的日志来源").foregroundStyle(.secondary)
      }
    }.listStyle(.inset)
    if !failures.isEmpty {
      DisclosureGroup("部分来源未能读取") {
        Text(failures.joined(separator: "\n")).font(.callout).textSelection(.enabled)
      }
    }
    DisclosureGroup("手动输入", isExpanded: $manual) {
      HStack {
        Picker("来源", selection: $kind) {
          Text("文件").tag("file")
          Text("服务").tag("journal")
          Text("容器").tag("docker")
          Text("Pod").tag("k8s")
        }.labelsHidden().fixedSize()
        TextField(kind == "file" ? "日志绝对路径" : "名称", text: $target)
          .textFieldStyle(.roundedBorder).onSubmit(submit)
        Button("跟踪", action: submit).disabled(
          target.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
      }
    }
    .task(id: generation) {
      units = []
      docker = []
      other = []
      failures = []
      pending = log.chosen == nil ? 2 : 3
      async let services: Void = fetch("service_list")
      async let containers: Void = fetch("docker_snapshot")
      if log.chosen != nil { await fetch("ssh_exec") }
      _ = await (services, containers)
    }
  }
  private func submit() {
    log.start(LogChoice(kind: kind, target: target.trimmingCharacters(in: .whitespacesAndNewlines)))
  }
  private func fetch(_ command: String) async {
    var args: Args = ["sessionId": .string(log.session)]
    if command == "ssh_exec" {
      args["command"] = .string(LogChoice.discover)
      args["timeoutMs"] = 10000
    }
    defer { if !Task.isCancelled { pending -= 1 } }
    do {
      let result = try await log.runtime.call(command, args)
      guard !Task.isCancelled else { return }
      switch command {
      case "service_list": units = LogChoice.units(result)
      case "docker_snapshot": docker = LogChoice.containers(result)
      default: other = LogChoice.extra(result["stdout"].text)
      }
    } catch {
      if !Task.isCancelled { failures.append(error.localizedDescription) }
    }
  }
}

private struct LogTextView: NSViewRepresentable {
  let log: LogSession
  let text: String
  let revision: Int
  final class Coordinator { var lastRevision: Int? }
  func makeCoordinator() -> Coordinator { Coordinator() }
  func makeNSView(context: Context) -> NSScrollView {
    let view = NSTextView.scrollableTextView()
    if let document = view.documentView as? NSTextView {
      document.isEditable = false
      document.isSelectable = true
      document.isRichText = false
      document.font = .monospacedSystemFont(ofSize: 12.5, weight: .regular)
      document.textContainerInset = NSSize(width: 5, height: 6)
      document.setAccessibilityLabel("实时日志")
      log.document = document
    }
    return view
  }
  func updateNSView(_ view: NSScrollView, context: Context) {
    guard let document = view.documentView as? NSTextView else { return }
    let old = document.string
    let resume = context.coordinator.lastRevision != revision
    guard old != text || resume else { return }
    let follow =
      resume || (!log.paused && document.bounds.maxY - view.documentVisibleRect.maxY < 18)
    let position = view.contentView.bounds.origin
    let selection = document.selectedRange()
    if old != text {
      if !old.isEmpty && text.hasPrefix(old) {
        let tail = (text as NSString).substring(from: (old as NSString).length)
        document.textStorage?.replaceCharacters(
          in: NSRange(location: (old as NSString).length, length: 0), with: tail)
      } else {
        document.string = text
      }
      if selection.length > 0, NSMaxRange(selection) <= (text as NSString).length,
        (text as NSString).substring(with: selection)
          == (old as NSString).substring(with: selection)
      {
        document.setSelectedRange(selection)
      }
    }
    if follow {
      document.scrollRangeToVisible(NSRange(location: (text as NSString).length, length: 0))
    } else {
      view.contentView.scroll(to: position)
    }
    context.coordinator.lastRevision = revision
  }
}
