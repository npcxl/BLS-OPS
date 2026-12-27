import AppKit
import OpsFFI
import UniformTypeIdentifiers

enum OpsEvent: Sendable {
  case agent(AgentEvent)
  case ssh(String, String)
  case transfer(JSON)
  case bytes(String, Data)
  case named(String, JSON)
}

// Rust calls concurrently. Snapshot subscribers under a lock and never hold it
// across yield/finish, which can synchronously invoke onTermination.
final class OpsEventBus: @unchecked Sendable {
  private let lock = NSLock()
  private var streams: [UUID: AsyncStream<OpsEvent>.Continuation] = [:]
  func stream() -> AsyncStream<OpsEvent> {
    let key = UUID()
    return AsyncStream { sink in
      lock.withLock { streams[key] = sink }
      sink.onTermination = { [weak self] _ in self?.remove(key) }
    }
  }
  private func remove(_ id: UUID) { lock.withLock { streams[id] = nil } }
  func publish(_ event: OpsEvent) {
    for sink in lock.withLock({ Array(streams.values) }) { sink.yield(event) }
  }
  func finish() { for sink in lock.withLock({ Array(streams.values) }) { sink.finish() } }
  fileprivate func receive(_ topic: String, _ data: Data) {
    if topic == "agent-event", let a = try? JSONDecoder().decode(AgentEvent.self, from: data) {
      publish(.agent(a))
      return
    }
    guard let value = try? JSONDecoder().decode(JSON.self, from: data) else { return }
    if topic.hasPrefix("ssh-output-") {
      publish(.ssh(String(topic.dropFirst(11)), value.text))
    } else if topic == "transfer-progress" {
      publish(.transfer(value))
    } else {
      publish(.named(topic, value))
    }
  }
}
private final class Pending: Sendable {
  let continuation: CheckedContinuation<Data, Error>
  init(_ c: CheckedContinuation<Data, Error>) { continuation = c }
}

@MainActor private func hostRequest(_ key: String, _ args: [String]) throws -> String {
  switch key {
  case "open", "save", "folders":
    let panel: NSSavePanel
    if key == "save" {
      panel = NSSavePanel()
      panel.nameFieldStringValue = args[0]
    } else {
      let open = NSOpenPanel()
      open.canChooseFiles = key != "folders"
      open.canChooseDirectories = key == "folders"
      open.allowsMultipleSelection = key == "folders"
      panel = open
    }
    if let ext = args.last, let type = UTType(filenameExtension: ext) {
      panel.allowedContentTypes = [type]
    }
    guard panel.runModal() == .OK else { return key == "folders" ? "[]" : "null" }
    if key == "folders", let open = panel as? NSOpenPanel {
      return try JSON.encode(open.urls.map(\.path)).serialized
    }
    return try JSON.encode(panel.url?.path).serialized
  case "url":
    guard let u = URL(string: args[0]), NSWorkspace.shared.open(u) else {
      throw WorkError("无法打开链接")
    }
  case "reveal": NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: args[0])])
  case "read": return JSON.string(NSPasteboard.general.string(forType: .string) ?? "").serialized
  case "write":
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(args[0], forType: .string)
  default: throw WorkError("未知系统请求")
  }
  return "null"
}

// Access serialized by OpsRuntime. shutdown joins Rust callbacks before the
// last strong reference to the bus is released.
private final class Instance: @unchecked Sendable {
  let handle: OpaquePointer
  let bus: OpsEventBus
  init(directory: URL, bus: OpsEventBus) throws {
    self.bus = bus
    let context = Unmanaged.passUnretained(bus).toOpaque()
    guard
      let h = ops_runtime_init(
        directory.path,
        { ctx, name, json in
          guard let ctx, let name, let json else { return }
          Unmanaged<OpsEventBus>.fromOpaque(ctx).takeUnretainedValue().receive(
            String(cString: name), Data(bytes: json, count: strlen(json)))
        }, context)
    else { throw WorkError("无法初始化本地数据库") }
    handle = h
    ops_set_bytes_callback(
      h,
      { ctx, key, ptr, n in
        guard let ctx, let key, let ptr else { return }
        Unmanaged<OpsEventBus>.fromOpaque(ctx).takeUnretainedValue().publish(
          .bytes(String(cString: key), Data(bytes: ptr, count: n)))
      }, context)
    ops_set_host_callback(
      h,
      { _, key, json in
        guard let key, let json,
          let args = try? JSONDecoder().decode(
            [String].self, from: Data(bytes: json, count: strlen(json)))
        else { return nil }
        let name = String(cString: key)
        guard let reply = DispatchQueue.main.sync(execute: { try? hostRequest(name, args) }) else {
          return nil
        }
        return strdup(reply)
      }, nil)
  }
  deinit {
    ops_runtime_shutdown(handle)
    bus.finish()
  }
}

/// Match the PTY limits in ops-core's ssh_shell_open and ssh_shell_resize.
struct PTYSize: Equatable, Sendable {
  static let minimumCols = 20
  static let minimumRows = 5
  let cols: UInt32
  let rows: UInt32

  init() {
    cols = 80
    rows = 24
  }
  init?(cols: Int, rows: Int) {
    // SwiftTerm subtracts the scroller even when AppKit proposes a zero-width view.
    guard cols > 0, rows > 0 else { return nil }
    self.cols = UInt32(min(300, max(Self.minimumCols, cols)))
    self.rows = UInt32(min(200, max(Self.minimumRows, rows)))
  }
}

actor OpsRuntime {
  nonisolated let bus = OpsEventBus()
  private var instance: Instance?
  private var next: UInt64 = 0
  func start(at directory: URL) throws {
    guard instance == nil else { return }
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    instance = try Instance(directory: directory, bus: bus)
  }
  func shutdown() { instance = nil }
  func invoke<T: Decodable & Sendable>(_ method: String, _ args: Args = [:], as type: T.Type)
    async throws -> T
  {
    guard let instance else { throw WorkError("运行时已关闭") }
    let payload = String(decoding: try JSONEncoder().encode(args), as: UTF8.self)
    next &+= 1
    let data: Data = try await withCheckedThrowingContinuation { c in
      let box = Unmanaged.passRetained(Pending(c))
      let accepted = ops_invoke(
        instance.handle, method, payload, next,
        { ctx, _, ok, reply in
          defer { ops_free_string(reply) }
          guard let ctx else { return }
          let c = Unmanaged<Pending>.fromOpaque(ctx).takeRetainedValue().continuation
          guard let reply else {
            c.resume(throwing: WorkError("空响应"))
            return
          }
          let data = Data(bytes: reply, count: strlen(reply))
          if ok {
            c.resume(returning: data)
          } else {
            let value = try? JSONDecoder().decode(JSON.self, from: data)
            let detail = value?["message"].text ?? ""
            c.resume(throwing: WorkError(detail.isEmpty ? (value?.text ?? "调用失败") : detail))
          }
        }, box.toOpaque())
      if !accepted {
        box.release()
        c.resume(throwing: WorkError("请求无效"))
      }
    }
    return try JSONDecoder().decode(T.self, from: data)
  }
  @discardableResult func call(_ method: String, _ args: Args = [:]) async throws -> JSON {
    try await invoke(method, args, as: JSON.self)
  }
  func write(_ bytes: Data, to shell: String) throws {
    guard let instance,
      bytes.withUnsafeBytes({
        ops_pty_write(instance.handle, shell, $0.bindMemory(to: UInt8.self).baseAddress, $0.count)
      })
    else { throw WorkError("终端输入队列已满或已关闭") }
  }
  func resize(_ shell: String, to size: PTYSize) {
    if let instance {
      _ = ops_pty_resize(instance.handle, shell, size.cols, size.rows)
    }
  }
}
