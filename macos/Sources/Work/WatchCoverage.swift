import SwiftUI

struct WatchCoverage {
  let sample: JSON
  let now: Int64
  init(_ sample: JSON, now: Int64 = Int64(Date.now.timeIntervalSince1970 * 1000)) {
    self.sample = sample
    self.now = now
  }
  var enabled: Bool { sample["enabled"] == 1 || sample["enabled"].flag }
  var isService: Bool {
    ["nginx", "docker", "kubernetes", "nodes", "systemd"].contains(sample["source"].text)
  }
  var waiting: Bool {
    sample["source"] != "database"
      && ["ops_ssh_waiting", "请先连接目标服务器", "SSH 连接已断开"].contains(sample["issue"].text)
  }
  var reconnect: Bool {
    enabled && sample["source"] != "database" && !sample["serverId"].text.hasPrefix("db:")
      && (waiting
        || ["SSH 执行中断，结果未确认", "OPS 未收到 SSH 执行结果，服务器状态未确认"].contains(sample["issue"].text))
  }
  var collecting: Bool {
    sample["collecting"].flag || sample["collecting"] == 1 || sample["lastAttempt"] == 0
  }
  var eligible: Bool { !gap.isEmpty && !reconnect && !collecting && sample["source"] != "database" }

  var gap: String {
    guard enabled else { return "" }
    if waiting { return "等待 SSH" }
    func time(_ key: String) -> Int64 { sample[key] == .null ? 0 : Int64(sample[key].text) ?? -1 }
    let read = time("lastRead")
    let log = time("lastLogAt")
    let event = time("lastEvent")
    if min(read, log, event) < 0 { return "采集时间无效" }
    if max(read, log, event) > now { return "采集时间晚于当前时间" }
    guard read > 0 else { return "尚无采集记录" }
    if now - read > 90_000 { return "采集已过期" }
    if !sample["issue"].text.isEmpty { return "采集未确认" }
    let faults = Int(sample["faults"].text) ?? 0
    if isService && faults == 0 {
      if sample["checked"] == 0 { return "未检查到对象" }
      if sample["faults"] == .null || sample["checked"] == .null { return "采集未确认" }
    }
    if sample["source"] == "waf", sample["wafReady"] != 1 && !sample["wafReady"].flag {
      return "等待审计数据"
    }
    let evidence = max(log, event)
    if !isService && sample["source"] != "database" && faults == 0
      && (evidence == 0 || now - evidence > 90_000 || evidence > read)
    {
      return "新日志未确认"
    }
    return ""
  }
}

extension Workspace {
  func retryCoverage(_ row: ExtremeWorkspace) {
    guard !loading.contains(row.id) else { return }
    loading.insert(row.id)
    let server = row.serverId
    Task {
      defer { loading.remove(row.id) }
      let reply: String
      do {
        let current = try await runtime.call("security_snapshot")
        let gaps = current["watches"].list.filter {
          $0["serverId"].text == server && $0["source"] != "database"
        }.map { WatchCoverage($0) }.filter { !$0.gap.isEmpty }
        var accepted = 0
        var failed = 0
        for gap in gaps where gap.eligible {
          guard chats.contains(where: { $0.id == row.id && $0.serverId == server }) else { return }
          let watch = gap.sample
          guard !watch["revision"].text.isEmpty else {
            failed += 1
            continue
          }
          do {
            try await runtime.call(
              "security_action",
              ["id": watch["id"], "action": "retry", "revision": watch["revision"]])
            accepted += 1
          } catch { failed += 1 }
        }
        var lines = [
          gaps.isEmpty
            ? "当前服务器没有覆盖不足的值守任务。" : "当前服务器有 \(gaps.count) 项覆盖不足，已提交 \(accepted) 项重试。采集结果以安全中心为准。"
        ]
        let pending = gaps.filter { !$0.reconnect && $0.collecting }.count
        if pending > 0 { lines.append("其中 \(pending) 项正在等待采集结果。") }
        if gaps.contains(where: \.reconnect) { lines.append("SSH 连接异常的任务请先重连，连接恢复后自动采集。") }
        if failed > 0 { lines.append("\(failed) 项未能提交，请刷新后重试。") }
        reply = lines.joined(separator: "\n")
        security = (try? await runtime.call("security_snapshot")) ?? current
      } catch { reply = "无法读取安全中心数据" }
      if chats.contains(where: { $0.id == row.id && $0.serverId == server }) {
        finishLocalRequest(row.id, text: row.draft, reply: reply)
      }
    }
  }
}

enum SecurityLabel {
  static let labels: [String: String] = [
    "firewall": "内核与防火墙",
    "audit": "Linux 账号审计",
    "nginx": "Nginx / OpenResty",
    "docker": "Docker 容器",
    "kubernetes": "Kubernetes Pod",
    "nodes": "Kubernetes 节点",
    "systemd": "系统服务",
    "http_flood": "疑似 HTTP DoS 流量",
    "distributed_flood": "疑似分布式 HTTP 洪峰",
    "syn_flood": "内核提示 SYN 队列压力",
    "port_scan": "疑似多端口探测",
    "account_change": "账号或用户组变更",
    "ssh_after_failures": "SSH 多次失败后登录成功",
    "waf_rce": "WAF 提示疑似命令执行",
    "waf_file": "WAF 提示疑似文件包含",
    "waf_xss": "WAF 提示疑似跨站脚本",
    "waf_ssrf": "WAF 提示疑似服务端请求伪造",
    "nginx_inactive": "网关服务未运行",
    "systemd_inactive": "系统服务未运行",
    "container_unstable": "容器重启中或已失效",
    "container_unhealthy": "容器健康检查失败",
    "container_stopped": "指定容器已停止",
    "container_exit": "容器异常退出",
    "node_not_ready": "集群节点未就绪",
    "pod_crashloop": "Pod 反复崩溃",
    "pod_image_pull": "Pod 镜像拉取失败",
    "pod_failed": "Pod 运行异常",
    "waf": "ModSecurity 审计日志",
    "waf_suspected": "WAF 发现可疑访问",
    "sqli_suspected": "WAF 提示疑似 SQL 注入",
    "sqli_blocked": "WAF 已拦截疑似 SQL 注入",
    "waf_blocked": "WAF 拦截请求",
    "authentication_required": "接口要求身份验证",
    "access_denied": "接口拒绝访问",
    "rate_limit_rejected": "网关限流拒绝",
    "too_many_requests": "请求过多",
    "server_error": "服务端错误",
    "service_failure": "服务异常日志",
    "database": "数据库值守",
    "database_watch": "保存数据库值守",
    "database_threshold": "数据库指标超限",
    "database_collection": "数据库采集失败",
    "ssh_failure": "SSH 认证失败",
    "collection_gap": "日志存在缺口",
    "collection_disconnected": "OPS 日志采集中断",
    "collection_pressure": "采集内存紧张",
    "collection_sampled": "采集超出预算",
    "collection_error": "采集器异常",
    "open": "待处理",
    "ack": "已认领",
    "false_positive": "误报",
    "closed": "已关闭",
    "recovered": "已恢复",
    "queued": "排队中",
    "accepted": "已受理",
    "failed": "投递失败",
    "merged": "已合并提醒",
    "sending": "发送中",
    "unknown": "投递状态未知",
    "cancelled": "已取消",
    "running": "正在研判",
    "direct": "直连",
    "unverified": "来源未经核实",
    "trusted_proxy": "可信代理配置",
    "lua": "Lua 安全事件",
    "access": "网关访问日志",
    "auth": "SSH 认证日志",
    "service": "服务错误日志",
    "log_access": "日志访问授权",
    "install": "安装采集器",
    "uninstall": "撤回采集器",
    "inspect": "立即巡检",
    "watch": "保存值守",
    "retry": "重试采集",
    "ai": "AI 研判",
    "analyze": "请求研判",
    "pause": "暂停",
    "remove": "移除",
    "mute": "静默",
    "unmute": "恢复提醒",
    "mail": "邮件配置",
  ]
  static func text(_ raw: String) -> String { labels[raw] ?? raw }
}

struct InspectionResult: View {
  let sample: JSON
  var body: some View {
    let events = sample["events"].list
    let checked = sample["checked"]
    let gap = sample["gap"].text
    let invalid = Int(sample["invalid"].text) ?? 0
    if checked == 0 || !gap.isEmpty || invalid > 0 {
      Text("结果不完整 · " + gap + " · 无效记录 \(invalid)").foregroundStyle(.orange)
    } else {
      Text(
        (checked == .null ? "最近 256 KiB 巡检结果" : "检查 \(checked.text) 个对象") + " · 异常 \(events.count)")
    }
    ForEach(Array(events.enumerated()), id: \.offset) { _, item in
      if item.list.count >= 8 {
        Text(summary(item.list, log: checked == .null)).textSelection(.enabled)
      }
    }
    Text("巡检不改变监听游标，不发邮件。没有匹配记录不能证明没有风险。").foregroundStyle(.secondary)
  }
  func summary(_ values: [JSON], log: Bool) -> String {
    guard values.count >= 8 else { return "结果不完整" }
    var parts = [
      Date(timeIntervalSince1970: Double(values[6].text) ?? 0).formatted(),
      SecurityLabel.text(values[0].text),
    ]
    if !values[1].text.isEmpty { parts += [values[1].text, SecurityLabel.text(values[2].text)] }
    parts += [values[3].text, values[4].text]
    if log { parts.append("≥ " + values[7].text) }
    return parts.filter { !$0.isEmpty }.joined(separator: " · ")
  }
}
