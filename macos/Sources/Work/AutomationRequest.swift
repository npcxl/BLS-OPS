import Foundation

struct AutomationRequest: Identifiable {
  let id = UUID()
  let owner: String
  let text: String
  let job: JSON
  static func recognizes(_ text: String) -> Bool {
    guard
      !text.workMatches(
        #"^(?:取消|删除|暂停|停止|不要|不用|别|如何|怎么|为什么|是否|查询|查看自动化|只(?:创建|生成|写|准备)|测试|能否|可不可以|能不能|解释|介绍|模拟|演示|cancel|delete|how\b|explain\b)|[?？]|示例|教程|昨天|前天|已于|不需要|不要|不用|无需|别安排|脚本|cron(?:tab)?\b|systemd\s*timer|\.sh\b|<html|<body|<!doctype|[\x60"]"#
      )
    else { return false }
    if text.workMatches(#"^(?:新建|创建|建立|添加|安排|设置|建|设)\s*(?:一个|个|一条|条)?\s*(?:自动化|定时)任务"#) {
      return true
    }
    return text.workMatches(
      #"^(?:定时|预约|计划于|schedule\b)|明天|后天|今晚|明晚|明早|tomorrow\b|每天|工作日|每周|每月|每隔|每\s*\d+\s*(?:分钟|小时)|(?:分钟|小时)后|\b(?:daily|weekly|monthly|weekdays|every \d+|in \d+ (?:hours?|minutes?))\b"#
    )
      && text.workMatches(
        "巡检|检查|检测|监控|统计|报告|查看|汇总|分析|审计|备份|执行|部署|发布|上线|check|inspect|audit|deploy|publish")
  }

  static func number(_ raw: String) -> Int? {
    if let value = Int(raw) { return (0...10080).contains(value) ? value : nil }
    let digits = Array("零一二三四五六七八九")
    let parts = raw.replacingOccurrences(of: "两", with: "二").components(separatedBy: "十")
    guard parts.count <= 2, !raw.isEmpty else { return nil }
    func single(_ s: String, empty: Int) -> Int? {
      if s.isEmpty { return empty }
      guard s.count == 1, let c = s.first else { return nil }
      return digits.firstIndex(of: c)
    }
    guard let first = single(parts[0], empty: 1) else { return nil }
    if parts.count == 1 { return first }
    guard let second = single(parts[1], empty: 0) else { return nil }
    return first * 10 + second
  }

  static func preview(row: ExtremeWorkspace, now: Date = .now, calendar cal: Calendar = .current)
    -> Self
  {
    let text = row.draft.trimmingCharacters(in: .whitespacesAndNewlines)
    let deploy =
      text.workMatches("部署|发布|上线|deploy|publish")
      && !text.workMatches("(检查|查询|查看|分析).*(部署|发布).*(状态|日志|历史|结果|记录)")
    let clockText = text.replacingOccurrences(
      of: #"(https?://|git@)[^\s，。；]+|\b(\d{1,3}\.){3}\d{1,3}(:\d+)?\b|/[\w./+-]+"#, with: " ",
      options: .regularExpression)
    var frequency = "once"
    var minutes = 0
    var due: Date?
    let offset = clockText.workCapture(
      #"(每隔?|every\s+|in\s+)?\s*([一二两三四五六七八九十\d]+)\s*(分钟|小时|minutes?|hours?)(后)?"#)
    if let m = offset, let amount = number(m[2]), amount > 0,
      !m[1].isEmpty || !m[4].isEmpty
    {
      minutes = amount * (m[3].workMatches("小时|hours?") ? 60 : 1)
      due = cal.date(byAdding: .minute, value: minutes, to: now)
      if m[1].workMatches("每|every") { frequency = "interval" }
    } else {
      if text.workMatches("工作日|每周一至周五|weekdays") {
        frequency = "weekdays"
      } else if text.workMatches("每天|每日|daily") {
        frequency = "daily"
      } else if text.workMatches("每周|weekly") {
        frequency = "weekly"
      } else if text.workMatches("每月|monthly") {
        frequency = "monthly"
      }
      if let m = clockText.workCapture(
        #"(凌晨|早上|上午|中午|下午|傍晚|晚上|今晚|明晚|明早)?\s*([零一二两三四五六七八九十\d]{1,3})(?:[:：](\d{2})|[点时](半|一刻|三刻|\d{1,2}分?)?|\s*([ap]m)\b)"#
      ),
        var hour = number(m[2]), hour < 24
      {
        let minute =
          Int(m[3]) ?? ["半": 30, "一刻": 15, "三刻": 45][m[4]]
          ?? Int(m[4].replacingOccurrences(of: "分", with: "")) ?? 0
        if hour < 12 && (m[1] + m[5]).workMatches("中午|下午|傍晚|晚上|今晚|明晚|pm") { hour += 12 }
        if hour == 12 && (m[1] + m[5]).workMatches("凌晨|上午|am") { hour = 0 }
        var match = DateComponents(hour: hour, minute: minute, second: 0)
        if frequency == "weekly", let weekday = clockText.workCapture("每周([一二三四五六日天])")?[1] {
          match.weekday = ["日": 1, "天": 1, "一": 2, "二": 3, "三": 4, "四": 5, "五": 6, "六": 7][weekday]
        }
        if frequency == "monthly", let day = clockText.workCapture(#"每月(\d{1,2})[号日]"#)?[1],
          let n = Int(day), (1...31).contains(n)
        {
          match.day = n
        }
        let days = text.contains("后天") ? 2 : text.workMatches("明天|明晚|明早|tomorrow") ? 1 : 0
        let start =
          days > 0
          ? cal.date(byAdding: .day, value: days, to: cal.startOfDay(for: now))?.addingTimeInterval(
            -1) ?? now : now
        if minute < 60 {
          due = cal.nextDate(after: start, matching: match, matchingPolicy: .strict)
          if frequency == "weekdays" {
            while let d = due, cal.isDateInWeekend(d) {
              due = cal.date(byAdding: .day, value: 1, to: d)
            }
          }
        }
      }
    }
    var spec: Args = [
      "workspaceId": .string(row.id), "serverId": .string(row.serverId),
      "title": .string(String(text.prefix(64))), "prompt": .string(text),
      "kind": deploy ? "deploy" : "check",
      "schedule": .object([
        "frequency": .string(deploy ? "once" : frequency), "minutes": .int(Int64(minutes)),
      ]),
    ]
    if deploy {
      let repo =
        text.workCapture(#"git@[\w.-]+:[\w./+-]+|https://[a-z\d.-]+(?::\d+)?/[\w./+-]+/[\w./+-]+"#)?
        .first ?? ""
      spec["repo"] = .string(repo)
      spec["source"] = "git"
      spec["gitRef"] = .string(
        text.workCapture(#"(?:分支|branch)\s*[:：]?\s*([\w./-]+)"#)?[1] ?? "main")
      spec["target"] = .string(
        text.workCapture(#"(?:到|至|目录|目标|to|target)\s*[:：]?\s*(/[\w./+-]+)"#)?[1] ?? "")
      spec["output"] = "."
    }
    let stamp = Int64((due?.timeIntervalSince1970 ?? 0) * 1000)
    return Self(
      owner: row.id, text: row.draft, job: .object(["spec": .object(spec), "dueAt": .int(stamp)]))
  }
}

extension Workspace {
  func finishLocalRequest(_ owner: String, text: String, reply: String) {
    edit(owner) { row in
      if row.draft == text { row.draft = "" }
      guard row.current?.active != true else { return }
      row.turns.append(Turn(prompt: text, answer: reply, status: "success", local: true))
    }
  }
}
