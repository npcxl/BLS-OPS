import Charts
import SwiftUI

struct WorkSample: Identifiable {
  let id: Date
  let cpu, memory, download, upload: Double?
  init(snapshot: JSON, time: Date) {
    id = time
    cpu = MonitorOverview.usage(snapshot["cpu"])
    memory = MonitorOverview.usage(snapshot["memory"])
    func total(_ field: String) -> Double? {
      let network = snapshot["network"].list
      let values = network.compactMap { Double($0[field].text) }.filter(\.isFinite)
      return !values.isEmpty && values.count == network.count ? values.reduce(0, +) : nil
    }
    download = total("receive_speed")
    upload = total("transmit_speed")
  }
}

@MainActor @Observable final class WorkMonitor {
  enum Tab: String, CaseIterable {
    case disk = "磁盘"
    case network = "网络"
    case process = "进程"
  }
  let session, owner: String
  var tab = Tab.disk
  var interval = 5
  var paused = false
  var snapshot = JSON.null
  var history = [WorkSample]()
  var failure = ""
  var busy = false
  @ObservationIgnored private var ticket = UUID()
  var unsupported: Bool { snapshot["supported"] == .bool(false) }
  init(session: String, owner: String) {
    self.session = session
    self.owner = owner
  }
  func accept(_ result: JSON, at date: Date = .now) {
    guard result["session_id"].text == session else { return }
    snapshot = result
    failure = ""
    guard result["supported"].flag else {
      history.removeAll()
      return
    }
    history.removeAll { date.timeIntervalSince($0.id) > 1800 || date <= $0.id }
    history.append(WorkSample(snapshot: result, time: date))
    let limit = 1800 / max(interval, 1)
    if history.count > limit { history.removeFirst(history.count - limit) }
  }
  func refresh(_ store: Workspace, manual: Bool = false) async {
    func active() -> Bool {
      store.selected == owner && store.session == session && store.monitors[owner] === self
        && store.inspector && store.selectedTab == .services && store.servicePanel == nil
    }
    guard active(), !busy, !unsupported, manual || !paused else { return }
    let attempt = UUID()
    ticket = attempt
    busy = true
    defer { if attempt == ticket { busy = false } }
    let args: Args = ["sessionId": .string(session)]
    do {
      let next = try await store.runtime.call("monitor_snapshot", args)
      guard active(), attempt == ticket, !Task.isCancelled else { return }
      accept(next)
    } catch {
      guard active(), attempt == ticket, !Task.isCancelled else { return }
      failure = error.localizedDescription
      // A failed sample alone is not evidence of a closed SSH connection.
      if (try? await store.runtime.call("ssh_status", args)) == .bool(false),
        active(), attempt == ticket, !Task.isCancelled, let server = store.server
      {
        store.sessions[server.id] = nil
      }
    }
  }
  func invalidate() {
    ticket = UUID()
    busy = false
  }
}

extension Workspace {
  func monitor(for session: String) -> WorkMonitor {
    if let current = monitors[selected], current.session == session { return current }
    let monitor = WorkMonitor(session: session, owner: selected)
    monitors[selected] = monitor
    return monitor
  }
}

struct WorkMonitorView: View {
  let store: Workspace
  @Bindable var monitor: WorkMonitor
  @Environment(\.scenePhase) var phase
  var snapshot: JSON { monitor.snapshot }
  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      HStack {
        Text("系统监控").font(.headline)
        Spacer()
        Button(monitor.paused ? "继续采集" : "暂停采集", systemImage: monitor.paused ? "play" : "pause") {
          monitor.paused.toggle()
        }.help(monitor.paused ? "继续采集" : "暂停采集")
        Button("刷新", systemImage: "arrow.clockwise") {
          Task { await monitor.refresh(store, manual: true) }
        }.disabled(monitor.busy).help("立即刷新")
        Picker("间隔", selection: $monitor.interval) {
          ForEach([2, 5, 10, 30], id: \.self) { seconds in Text("\(seconds) 秒").tag(seconds) }
        }.labelsHidden().fixedSize()
      }.labelStyle(.iconOnly).buttonStyle(.borderless).disabled(monitor.unsupported)
      if !monitor.failure.isEmpty { WorkIssue(monitor.failure) }
      if monitor.unsupported {
        Text(
          snapshot["unsupported_reason"].text.isEmpty
            ? "当前主机不支持采集" : snapshot["unsupported_reason"].text
        )
        .foregroundStyle(.secondary)
      } else if let latest = monitor.history.last {
        let system = snapshot["system"]
        Text(
          [
            system["hostname"].text, system["os_name"].text, system["kernel"].text,
            latest.id.formatted(date: .omitted, time: .standard),
          ].filter { !$0.isEmpty }.joined(separator: " · ")
        )
        .font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
        MonitorOverview(snapshot: snapshot) { path in
          store.browseRemote(path, session: monitor.session)
        }
        let cpu = snapshot["cpu"]
        LabeledContent(
          "平均负载",
          value: ["load_1", "load_5", "load_15"].map { cpu[$0].text.isEmpty ? "—" : cpu[$0].text }
            .joined(separator: " / "))
        ForEach(snapshot["gpus"].list.indices, id: \.self) { index in
          let gpu = snapshot["gpus"].list[index]
          LabeledContent(
            gpu["name"].text,
            value: gpu["utilization_percent"].text + "% · " + gpu["temperature_c"].text + " °C")
        }
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 140))], spacing: 12) {
          graph("CPU", \.cpu, .blue)
          graph("内存", \.memory, .purple)
          graph("下载", \.download, .teal, speed: true)
          graph("上传", \.upload, .orange, speed: true)
        }
        if store.inspectorExpanded { details }
      } else if monitor.busy {
        ProgressView("采集中…").controlSize(.small)
      } else if monitor.paused {
        Text("已暂停采集")
      }
    }
    .padding(.vertical, 6)
    .task(id: [monitor.interval, monitor.paused ? 1 : 0, phase == .background ? 1 : 0]) {
      guard phase != .background, !monitor.paused else { return }
      while !Task.isCancelled && !monitor.unsupported {
        await monitor.refresh(store)
        do { try await Task.sleep(for: .seconds(monitor.interval)) } catch { return }
      }
    }.onDisappear { monitor.invalidate() }
  }
  private func graph(
    _ title: String, _ key: KeyPath<WorkSample, Double?>, _ color: Color, speed: Bool = false
  ) -> some View {
    let last = monitor.history.last?[keyPath: key]
    return VStack(alignment: .leading, spacing: 4) {
      LabeledContent(
        title, value: last.map { speed ? Self.rate($0) : MonitorOverview.percent($0) } ?? "—"
      )
      .font(.callout).monospacedDigit()
      Chart(monitor.history) { sample in
        if let value = sample[keyPath: key] {
          if monitor.history.count == 1 {
            PointMark(x: .value("时间", sample.id), y: .value(title, value))
          } else {
            LineMark(x: .value("时间", sample.id), y: .value(title, value))
          }
        }
      }.chartXAxis(.hidden).chartYAxis(.hidden).foregroundStyle(color).frame(height: 48)
    }
  }
  static func rate(_ value: Double) -> String {
    guard value.isFinite, value >= 0, value < Double(Int64.max) else { return "—" }
    return ByteCountFormatter.string(fromByteCount: Int64(value), countStyle: .file) + "/s"
  }
  private var details: some View {
    VStack(spacing: 8) {
      Picker("监控明细", selection: $monitor.tab) {
        ForEach(WorkMonitor.Tab.allCases, id: \.self) { Text($0.rawValue).tag($0) }
      }.pickerStyle(.segmented).labelsHidden()
      switch monitor.tab {
      case .disk:
        rows(
          "disks", ["挂载点", "设备", "类型", "总计", "可用", "使用率"],
          ["mount_point", "device", "filesystem", "total", "available", "usage_percent"])
      case .network:
        rows(
          "network", ["接口", "下载", "上传", "累计接收", "累计发送"],
          ["interface", "receive_speed", "transmit_speed", "received_bytes", "transmitted_bytes"])
      case .process:
        rows(
          "processes", ["PID", "进程", "用户", "CPU", "内存", "状态", "启动时间"],
          ["pid", "command", "user", "cpu_percent", "memory_percent", "status", "started_at"])
      }
    }
  }
  private func rows(_ key: String, _ titles: [String], _ fields: [String]) -> some View {
    let items = snapshot[key].list
    return ScrollView(.horizontal) {
      Grid(alignment: .leading, horizontalSpacing: 18, verticalSpacing: 6) {
        GridRow { ForEach(titles, id: \.self) { Text($0).fontWeight(.medium) } }
        Divider()
        ForEach(items.indices, id: \.self) { index in
          GridRow {
            ForEach(fields, id: \.self) { field in
              let value = items[index][field].text
              if field == "mount_point", ServiceDetailFacts.valid(value) {
                Button(value) { store.browseRemote(value, session: monitor.session) }
                  .buttonStyle(.link).workActionCursor().help("在远程文件中打开 " + value)
              } else {
                Text(format(value, field)).textSelection(.enabled)
              }
            }
          }
        }
      }.font(.callout.monospacedDigit())
      if items.isEmpty { Text("未获取明细").foregroundStyle(.secondary) }
    }.frame(maxWidth: .infinity, alignment: .leading)
  }
  private func format(_ value: String, _ field: String) -> String {
    if field.hasSuffix("_speed"), let n = Double(value) { return Self.rate(n) }
    if field.hasSuffix("_percent"), let n = Double(value) { return MonitorOverview.percent(n) }
    if field.hasSuffix("_bytes") || field == "available" || field == "total", let n = Int64(value) {
      return ByteCountFormatter.string(fromByteCount: n, countStyle: .file)
    }
    return value.isEmpty ? "—" : value
  }
}
