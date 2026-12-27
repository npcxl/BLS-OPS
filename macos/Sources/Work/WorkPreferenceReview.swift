import SwiftUI

/// The composer can propose only known values. Credentials, host grants,
/// destructive actions and arbitrary defaults keys never enter this path.
struct WorkPreferenceEdit: Equatable, Identifiable {
  static let limits = [0, 15, 25, 40, 60]
  static func roundLimit(_ prefs: UserDefaults) -> Int {
    let n = prefs.integer(forKey: "work.maxRounds")
    return limits.contains(n) ? n : 0
  }
  let id: String
  let label: String
  let options: [String]
  let values: [JSON]
  let prior: JSON
  var selection: Int?
  var before: String {
    values.firstIndex(of: prior).map { options[$0] } ?? prior.text
  }
  func current(_ prefs: UserDefaults) -> JSON {
    guard let v = prefs.object(forKey: id) else { return prior }
    switch prior {
    case .bool: return .bool(prefs.bool(forKey: id))
    case .int: return .int(Int64(prefs.integer(forKey: id)))
    default: return .string(v as? String ?? "")
    }
  }
  static func parse(_ text: String, prefs: UserDefaults = .standard) -> [Self]? {
    guard text.utf16.count < 240,
      !text.workMatches(#"不要|不用|[？?]|示例|举例|关于|教程|https?://|部署|服务器上|解释|分析|如何|怎么|检查|记住|记下"#),
      text.workMatches(
        #"设置|切换|改成|改为|调整|开启|启用|打开|关闭|关掉|禁用|停用|配置|设为|设成|修改|隐藏|显示|取消|去掉|set\b|switch|enable|disable|turn (?:on|off)|change"#
      )
    else { return nil }
    var changes = [Self]()
    for part in text.components(separatedBy: CharacterSet(charactersIn: ",，;；、")).filter({
      !$0.isEmpty
    }) {
      func put(
        _ id: String, _ label: String, _ titles: [String], _ values: [JSON], _ fallback: JSON,
        _ index: Int?
      ) {
        let item = Self(
          id: id, label: label, options: titles, values: values, prior: fallback, selection: index)
        changes.append(
          Self(
            id: id, label: label, options: titles, values: values, prior: item.current(prefs),
            selection: index))
      }
      let number = part.workCapture(#"(\d+)\s*(分钟|分|秒|minutes?|seconds?)?"#)
      let n = number.flatMap { Int($0[1]) }
      if part.workMatches("最大(?:执行|任务)?轮数|执行轮数|轮数(?:限制|上限)|max(?:imum)? rounds|round limit") {
        let next = part.workMatches("不限|无限|去掉|取消|关闭|no limit|unlimited") ? 0 : n
        put(
          "work.maxRounds", "最大执行轮数", limits.map { $0 == 0 ? "不限轮数" : "\($0) 轮" },
          limits.map { .int(Int64($0)) }, 0, next.flatMap { limits.firstIndex(of: $0) })
      } else if part.workMatches("命令(?:执行)?超时|审批(?:等待)?超时|command timeout|approval timeout") {
        let approval = part.workMatches("审批|approval")
        let choices = approval ? [300, 900, 1800, 0] : [120, 300, 600, 1200]
        let minutes = number?[2].workMatches("分|min") == true
        let seconds = n.flatMap { (0...3600).contains($0) ? $0 * (minutes ? 60 : 1) : nil }
        let next = approval && part.workMatches("不超时|不限") ? 0 : seconds
        put(
          approval ? "approvalTimeout" : "commandTimeout", approval ? "审批等待超时" : "单条命令超时",
          choices.map { $0 == 0 ? "不超时" : "\($0 / 60) 分钟" }, choices.map { .int(Int64($0)) },
          approval ? 300 : 600, next.flatMap { choices.firstIndex(of: $0) })
      } else if part.workMatches("对话字号|正文字号|回复字号|font size") {
        let sizes = Array(12...22)
        put(
          "replyFontSize", "对话正文字号", sizes.map { "\($0) pt" }, sizes.map { .int(Int64($0)) }, 14,
          n.flatMap { sizes.firstIndex(of: $0) })
      } else if part.workMatches("深色模式|浅色模式|界面主题|深色主题|浅色主题|dark mode|light mode") {
        put(
          "appearance", "外观主题", ["跟随系统", "浅色", "深色"], ["system", "light", "dark"], "system",
          part.workMatches("跟随|关闭|system")
            ? 0 : part.workMatches("浅色|light") ? 1 : part.workMatches("深色|dark") ? 2 : nil)
      } else if part.workMatches("回复语言|reply language") {
        put(
          "replyLanguage", "回复语言", ["跟随界面", "中文", "English"], ["auto", "zh", "en"], "auto",
          part.workMatches("跟随|auto")
            ? 0 : part.workMatches("中文|chinese") ? 1 : part.workMatches("英语|英文|english") ? 2 : nil)
      } else if part.workMatches("运行中发消息|执行中发消息|运行时发送|发送方式|while running") {
        put(
          "sendQueue", "运行中发送", ["补充", "排队"], [false, true], true,
          part.workMatches("排队|queue") ? 1 : part.workMatches("补充|steer") ? 0 : nil)
      } else {
        let switches: [(String, String, String, Bool, Bool)] = [
          ("后台通知|桌面通知", "work.notifyOff", "后台通知", true, true),
          ("操作提示音|提示音", "work.mute", "操作提示音", true, true),
          ("跟随最新|跟随到底部|自动跟随", "followLatest", "跟随最新回复", true, false),
          ("默认收起计划|收起执行计划", "collapsePlans", "默认收起计划", true, false),
          ("内部纠错步骤", "showInternal", "显示内部纠错步骤", false, false),
          ("操作自动纠错", "work.recoveryOff", "操作自动纠错", true, true),
          ("长期记忆", "work.memoryOff", "使用长期记忆", true, true),
        ]
        guard
          let (_, key, name, enabled, invert) = switches.first(where: { part.workMatches($0.0) }),
          part.workMatches("开启|启用|打开|关闭|关掉|禁用|停用|隐藏|显示|enable|disable|turn on|turn off")
        else { return nil }
        put(
          key, name, ["关闭", "开启"], [.bool(invert), .bool(!invert)], .bool(enabled != invert),
          part.workMatches("关闭|关掉|禁用|停用|隐藏|disable|turn off") ? 0 : 1)
      }
    }
    guard !changes.isEmpty, Set(changes.map(\.id)).count == changes.count else { return nil }
    return changes
  }
}

struct PreferenceReview: Identifiable {
  let id = UUID()
  let owner: String
  var changes: [WorkPreferenceEdit]
  func apply(owner current: String, prefs: UserDefaults = .standard) throws {
    guard owner == current, !changes.isEmpty,
      changes.allSatisfy({
        $0.current(prefs) == $0.prior && $0.values.indices.contains($0.selection ?? -1)
      })
    else { throw WorkError("对话或设置已变化，请重新核对。") }
    for change in changes {
      guard let index = change.selection else { return }
      switch change.values[index] {
      case .int(let n): prefs.set(Int(n), forKey: change.id)
      case .bool(let b): prefs.set(b, forKey: change.id)
      case .string(let s): prefs.set(s, forKey: change.id)
      default: break
      }
    }
  }
}

struct WorkPreferenceReview: View {
  let store: Workspace
  @State var review: PreferenceReview
  @State private var error = ""
  @Environment(\.dismiss) private var dismiss
  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text("确认修改设置").font(.title3.weight(.semibold))
      Form {
        ForEach($review.changes) { $edit in
          Picker(selection: $edit.selection) {
            Text("请选择").tag(Int?.none)
            ForEach(edit.options.indices, id: \.self) { i in Text(edit.options[i]).tag(Optional(i))
            }
          } label: {
            Text(edit.label)
            Text("当前 · " + edit.before).foregroundStyle(.secondary)
          }
        }
      }.formStyle(.grouped)
      if !error.isEmpty { WorkIssue(error) }
      HStack {
        Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
        Spacer()
        Button("确认修改") {
          do {
            try review.apply(owner: store.selected)
            dismiss()
          } catch { self.error = error.localizedDescription }
        }.disabled(review.changes.contains { $0.selection == nil }).keyboardShortcut(.defaultAction)
      }
    }.padding(20).frame(width: 460, height: min(560, 175 + CGFloat(review.changes.count) * 64))
  }
}
