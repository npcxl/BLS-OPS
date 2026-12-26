import SwiftUI

// Keep names, requirements and read-only checks in sync with extreme-core/mcp-capabilities.ts.
struct WorkSkill: Identifiable, Sendable {
  let id, name, detail: String
  let requirement: String?
  static let all: [Self] = [
    .init(id: "inspect", name: "服务器巡检", detail: "通过当前 SSH 连接执行只读命令，适合先了解机器现状。", requirement: nil),
    .init(
      id: "security", name: "服务器安全巡检",
      detail: "只读巡检：先确定范围，再按证据覆盖资产、SSH、补丁、Web/TLS、数据库、凭证、日志与备份；遇到 Docker / K8s / 云资源按实际权限扩展。",
      requirement: nil),
    .init(id: "logs", name: "实时日志", detail: "沿用现有日志通道；连接断开时不可用。", requirement: nil),
    .init(id: "files", name: "远程文件", detail: "受任务权限与备份策略约束；只读档会拒绝写入。", requirement: nil),
    .init(
      id: "dns", name: "DNS / TLS / HTTP", detail: "需要当前服务器能执行 dig / curl 等只读命令。",
      requirement: "dns"),
    .init(
      id: "docker", name: "Docker / Compose", detail: "检测到 docker 后默认启用；未安装时不可用。",
      requirement: "docker"),
    .init(
      id: "nginx", name: "Nginx / 站点排查", detail: "支持宿主机和容器中的 Nginx。根据实际部署方式核对站点与配置，操作受当前权限限制。",
      requirement: nil),
    .init(
      id: "systemd", name: "systemd", detail: "检测到 systemctl 后默认启用。重启 SSH 或网络服务仍需确认。",
      requirement: "systemd"),
    .init(
      id: "database", name: "数据库排查",
      detail: "支持宿主机和容器中的 MySQL、MariaDB、PostgreSQL 与 Redis。查询数据库仍需要相应的连接权限。", requirement: nil),
    .init(
      id: "cluster", name: "Kubernetes", detail: "核实当前集群与命名空间，关联工作负载、实例状态和近期事件，指出异常开始时间。",
      requirement: nil),
    .init(
      id: "git", name: "Git", detail: "先核对仓库、分支和未提交改动。私有仓库可在「设置 → Git 密钥」中授权。", requirement: nil),
    .init(
      id: "release", name: "构建部署", detail: "核实构建方式、制品和目标版本，变更前说明回退条件，发布后验证实际版本和服务健康。",
      requirement: nil),
    .init(
      id: "resources", name: "资源分析", detail: "对比带时间的资源样本，区分瞬时高峰与持续压力。缺少历史样本时说明观察窗口。",
      requirement: nil),
    .init(
      id: "timers", name: "定时任务", detail: "核实调度来源、执行用户、时区、最近结果与下次触发时间，标注无法确认项。", requirement: nil),
    .init(
      id: "backups", name: "备份恢复", detail: "核验备份和目标身份，先展示差异及恢复影响，得到明确恢复授权后再按权限执行，最后回读验证。",
      requirement: nil),
    .init(
      id: "apps", name: "应用诊断", detail: "根据实际运行时关联服务、版本、启动方式与近期异常，区分已核实原因和待验证推断。", requirement: nil),
    .init(
      id: "latency", name: "性能分析", detail: "对齐同一时间窗口的耗时、吞吐、已有慢查询统计和资源数据，不根据单点断定原因。",
      requirement: nil),
  ]
  static let probe = [
    "echo @@@docker; if command -v docker >/dev/null 2>&1; then echo yes; else echo no; fi",
    "echo @@@compose; if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then echo yes; else echo no; fi",
    "echo @@@nginx; if command -v nginx >/dev/null 2>&1 || test -d /etc/nginx; then echo yes; else echo no; fi",
    "echo @@@systemd; if command -v systemctl >/dev/null 2>&1; then echo yes; else echo no; fi",
    "echo @@@database; if command -v mysql >/dev/null 2>&1 || command -v mariadb >/dev/null 2>&1 || command -v psql >/dev/null 2>&1 || command -v redis-cli >/dev/null 2>&1; then echo yes; else echo no; fi",
    "echo @@@dns; if command -v dig >/dev/null 2>&1 || command -v getent >/dev/null 2>&1 || command -v curl >/dev/null 2>&1; then echo yes; else echo no; fi",
  ].joined(separator: "; ")
  static func parse(_ text: String) throws -> Set<String> {
    var seen = [String: Bool]()
    var key: String?
    for raw in text.split(whereSeparator: \.isNewline) {
      let line = raw.trimmingCharacters(in: .whitespaces)
      if line.hasPrefix("@@@") {
        key = String(line.dropFirst(3))
      } else if let name = key, ["yes", "no"].contains(line) {
        seen[name] = line == "yes"
        key = nil
      }
    }
    guard
      ["docker", "compose", "nginx", "database", "dns", "systemd"].allSatisfy({ seen[$0] != nil })
    else {
      throw WorkError("环境检测未返回完整结果。")
    }
    return Set(seen.compactMap { $0.value ? $0.key : nil })
  }
  func available(_ checks: Set<String>?) -> Bool {
    requirement.map { checks?.contains($0) == true } ?? true
  }
  func reason(_ checks: Set<String>?) -> String? {
    if !available(checks) {
      if checks == nil { return "请重新检测服务器环境" }
      return [
        "dns": "未检测到 dig、getent 或 curl", "docker": "未检测到 docker 命令", "systemd": "未检测到 systemctl 命令",
      ][requirement ?? ""]
    }
    guard let checks else { return nil }
    switch id {
    case "nginx" where !checks.contains("nginx"): return "宿主机未检测到 Nginx，仍可排查容器和自定义安装"
    case "database" where !checks.contains("database"): return "宿主机未检测到数据库客户端，仍可排查容器和服务状态"
    case "docker" where !checks.contains("compose"): return "Docker 已检测到，Compose 版本检查未通过"
    default: return nil
    }
  }
}
extension ExtremeWorkspace {
  func builtins(_ checks: Set<String>?, input: String) -> [String] {
    let audit =
      input.range(
        of:
          #"安全(?:性)?\s*(?:检查|巡检|审计|评估|扫描|排查|加固|体检)|(?:检查|巡检|审计|评估|扫描|排查).{0,12}安全|security\s*(?:audit|check|review|scan|assessment|hardening)|pentest|vulnerabilit"#,
        options: [.regularExpression, .caseInsensitive]) != nil
    return WorkSkill.all.filter {
      $0.available(checks) && (audit || $0.id != "security")
        && disabledSkills?.contains($0.id) != true
    }.map(\.id)
  }
}

extension Workspace {
  func checkSkills(_ row: ExtremeWorkspace) {
    let host = row.serverId
    guard row.database == nil, let session = sessions[host] else { return }
    perform {
      await self.probeSkills(for: session, host: host, manual: true)
    }
  }

  func probeSkills(for session: String, host: String, manual: Bool = false) async {
    guard !session.isEmpty, probing.insert(session).inserted else { return }
    defer { probing.remove(session) }
    do {
      let report = try await runtime.call(
        "ssh_exec",
        ["sessionId": .string(session), "command": .string(WorkSkill.probe), "timeoutMs": 15000])
      guard sessions[host] == session else { return }
      guard report["exit_code"] == 0, !report["truncated"].flag else {
        throw WorkError("服务器环境检测失败。")
      }
      let parsed = try WorkSkill.parse(report["stdout"].text)
      if manual || chats.allSatisfy({ $0.serverId != host || $0.queue.isEmpty }) {
        skillChecks[session] = parsed
      }
      failedChecks.remove(session)
    } catch {
      if sessions[host] == session {
        failedChecks.insert(session)
        if manual { skillChecks[session] = nil }
      }
    }
  }
}

struct McpSkills: View {
  let store: Workspace
  var row: ExtremeWorkspace? {
    guard let row = store.chat, row.database == nil, store.session != nil else {
      return nil
    }
    return row
  }
  var body: some View {
    let id = store.session ?? ""
    let checks = store.skillChecks[id]
    let busy = store.probing.contains(id)
    let available = WorkSkill.all.filter { $0.available(checks) }
    let selected = available.filter { row?.disabledSkills?.contains($0.id) != true }.count
    Section("技能") {
      HStack {
        Text(row == nil ? "需要先连接服务器" : store.displayServer + " · 已启用 \(selected) 项")
          .foregroundStyle(.secondary)
        Spacer()
        if let row {
          Button(selected == available.count ? "取消全选" : "全选可用") {
            let ids = Set(available.map(\.id))
            store.edit(row.id) { chat in
              let old = chat.disabledSkills ?? []
              chat.disabledSkills =
                selected == available.count ? old.union(ids) : old.subtracting(ids)
            }
          }
        }
        Button(busy ? "检查环境…" : "重新检测", systemImage: "arrow.clockwise") {
          if let row { store.checkSkills(row) }
        }.disabled(row == nil || busy)
      }
      if store.failedChecks.contains(id) { Text("环境检测失败，基础技能仍可使用。请重新检测。").foregroundStyle(.orange) }
      LazyVGrid(
        columns: [GridItem(.adaptive(minimum: 245), alignment: .topLeading)], alignment: .leading,
        spacing: 12
      ) {
        ForEach(WorkSkill.all) { skill in
          let enabled = row != nil && skill.available(checks)
          VStack(alignment: .leading, spacing: 5) {
            HStack {
              Toggle(
                skill.name,
                isOn: Binding(
                  get: { enabled && row?.disabledSkills?.contains(skill.id) != true },
                  set: { value in
                    guard let row, enabled else { return }
                    store.edit(row.id) { chat in
                      var disabled = chat.disabledSkills ?? []
                      if value { disabled.remove(skill.id) } else { disabled.insert(skill.id) }
                      chat.disabledSkills = disabled
                    }
                  })
              ).toggleStyle(.checkbox).disabled(!enabled)
              Spacer()
              if !enabled {
                Text(row == nil ? "待连接" : busy ? "检查中" : "不可用").font(.caption).foregroundStyle(
                  .secondary)
              }
            }
            Text(skill.detail).font(.caption).foregroundStyle(.secondary).fixedSize(
              horizontal: false, vertical: true)
            if row != nil, let hint = skill.reason(checks) {
              Text(hint).font(.caption).foregroundStyle(.orange)
            }
          }.padding(.vertical, 4)
        }
      }
    }
  }
}
