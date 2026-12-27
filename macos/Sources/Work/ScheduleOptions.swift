import SwiftUI

struct ScheduleOptions {
  var frequency = "once"
  var interval = "30"
  var ending = false
  var until = Date.now.addingTimeInterval(86400)
  var notify = "off"
  var channels = Set<String>()
  var additional = Set<String>()

  init(_ spec: JSON = .null) {
    let schedule = spec["schedule"]
    if !schedule["frequency"].text.isEmpty { frequency = schedule["frequency"].text }
    if frequency == "interval" { interval = schedule["minutes"].text }
    if let stamp = Double(schedule["until"].text), stamp > 0 {
      ending = true
      until = Date(timeIntervalSince1970: stamp / 1000)
    }
    if !spec["notify"].text.isEmpty { notify = spec["notify"].text }
    channels = Set(spec["channels"].list.map(\.text))
  }

  func end(_ cal: Calendar) -> Date? {
    guard ending && frequency != "once" else { return nil }
    return cal.date(byAdding: .day, value: 1, to: cal.startOfDay(for: until))?.addingTimeInterval(
      -0.001)
  }
  var validInterval: Bool { frequency != "interval" || (5...10080).contains(Int(interval) ?? 0) }

  func upcoming(_ first: Date, calendar: Calendar = .current) -> [Date] {
    guard frequency != "once", validInterval else { return [first] }
    var result = [first]
    for i in 1..<370 {
      let next: Date?
      switch frequency {
      case "interval": next = first.addingTimeInterval(Double(i * (Int(interval) ?? 0) * 60))
      case "monthly": next = calendar.date(byAdding: .month, value: i, to: first)
      default:
        next = calendar.date(byAdding: .day, value: frequency == "weekly" ? i * 7 : i, to: first)
      }
      guard let next, next <= (end(calendar) ?? Date.distantFuture) else { break }
      if frequency == "weekdays" && [1, 7].contains(calendar.component(.weekday, from: next)) {
        continue
      }
      if frequency != "interval"
        && calendar.dateComponents([.hour, .minute], from: next)
          != calendar.dateComponents([.hour, .minute], from: first)
      {
        continue
      }
      result.append(next)
      if result.count == 3 { break }
    }
    return result
  }

  func choices(_ list: [ExtremeWorkspace], row: ExtremeWorkspace) -> [ExtremeWorkspace] {
    var used = Set([row.serverId])
    return list.filter {
      $0.database == nil && !$0.serverId.isEmpty && used.insert($0.serverId).inserted
    }
  }

  func applying(
    to input: Args, row: ExtremeWorkspace, candidates: [ExtremeWorkspace], creating: Bool
  ) throws -> Args {
    var spec = input
    let deploy = spec["kind"] == "deploy"
    guard deploy || validInterval else { throw WorkError("间隔应为 5 至 10080 分钟") }
    let extra = choices(candidates, row: row).filter { additional.contains($0.id) }
    guard extra.count == additional.count, extra.count <= 19, extra.isEmpty || (creating && !deploy)
    else {
      throw WorkError("巡检目标已变化或超过 20 台，请重新选择。")
    }
    spec["additional"] = .array(
      extra.map { .object(["serverId": .string($0.serverId), "workspaceId": .string($0.id)]) })
    spec["notify"] = .string(notify)
    spec["channels"] = .array(notify == "off" ? [] : channels.sorted().map(JSON.string))
    let cutoff = deploy ? nil : end(.current)
    spec["schedule"] = .object([
      "frequency": .string(deploy ? "once" : frequency),
      "minutes": .int(!deploy && frequency == "interval" ? Int64(interval) ?? 0 : 0),
      "until": .int(Int64(((cutoff?.timeIntervalSince1970 ?? 0) * 1000).rounded())),
    ])
    return spec
  }
}

struct ScheduleFields: View {
  let store: Workspace
  let row: ExtremeWorkspace
  let candidates: [ExtremeWorkspace]
  let deploy, creating: Bool
  let date: Date?
  @Binding var options: ScheduleOptions
  @State private var routes: [JSON] = []
  @State private var error = ""
  @State private var fetching = false
  var body: some View {
    if !deploy {
      let choices = options.choices(candidates, row: row)
      if creating && !choices.isEmpty {
        DisclosureGroup("同时巡检其他服务器 · \(1+options.additional.count)") {
          ForEach(choices) { other in
            let server = store.servers.first { $0.id == other.serverId }
            Toggle(
              "\(server?.name ?? "") · \(server?.host ?? "") · \(other.title)",
              isOn: membership($options.additional, other.id)
            )
            .disabled(options.additional.count >= 19 && !options.additional.contains(other.id))
          }
          Text("各服务器独立排期和记录结果，绑定所列对话。").foregroundStyle(.secondary)
        }
      }
      Picker("重复方式", selection: $options.frequency) {
        Text("仅一次").tag("once")
        Text("每天").tag("daily")
        Text("每周一至周五").tag("weekdays")
        Text("每周").tag("weekly")
        Text("每月").tag("monthly")
        Text("固定间隔").tag("interval")
      }
      if options.frequency == "interval" {
        TextField("间隔（分钟）", text: $options.interval)
        if !options.validInterval { Text("间隔应为 5 至 10080 分钟").foregroundStyle(.orange) }
      }
      if options.frequency != "once" {
        Toggle("指定截止日期", isOn: $options.ending)
        if options.ending {
          DatePicker("截止日期", selection: $options.until, displayedComponents: .date)
        }
        if let date, options.validInterval {
          LabeledContent("接下来运行") {
            VStack(alignment: .trailing) {
              ForEach(options.upcoming(date), id: \.self) { d in
                Text(d.formatted(date: .abbreviated, time: .shortened))
              }
            }
          }
        }
      }
    }
    Picker("结果通知", selection: $options.notify) {
      Text("不通知").tag("off")
      Text("仅异常或错过").tag("errors")
      Text("每次执行结果").tag("all")
    }.onChange(of: options.notify) { _, mode in if mode == "off" { options.channels = [] } }
    if options.notify != "off" {
      Group {
        if fetching {
          ProgressView().controlSize(.small)
        } else if !error.isEmpty {
          Text(error).foregroundStyle(.orange)
          Button("重试") { Task { await load() } }
        } else {
          DeliveryPicker(channels: routes, selected: $options.channels)
        }
      }.task { await load() }
    }
  }
  private func membership(_ set: Binding<Set<String>>, _ id: String) -> Binding<Bool> {
    Binding(
      get: { set.wrappedValue.contains(id) },
      set: { on in
        if on { set.wrappedValue.insert(id) } else { set.wrappedValue.remove(id) }
      })
  }
  private func load() async {
    guard !fetching else { return }
    fetching = true
    defer { fetching = false }
    do {
      routes = try await store.runtime.call("notification_channels")["channels"].list
      error = ""
    } catch { self.error = error.localizedDescription }
  }
}
