import LocalAuthentication
import SwiftUI

struct SettingsView: View {
  @Bindable var store: Workspace
  @AppStorage("touchID") var biometric = false
  @AppStorage("appearance") var appearance = "system"
  @AppStorage("sendQueue") var queue = true
  @AppStorage("collapsePlans") var collapsed = false
  @AppStorage("showInternal") var detailed = false
  @AppStorage("replyLanguage") var language = "auto"
  @AppStorage("approvalTimeout") var approvalTimeout = 300
  @AppStorage("commandTimeout") var commandTimeout = 600
  @State var issue = ""
  var body: some View {
    if !store.ready {
      Text("请先解锁主窗口")
    } else {
      TabView {
        ModelsSettings(store: store).tabItem { Label("模型", systemImage: "cpu") }
        Form {
          Picker("运行中发送", selection: $queue) {
            Text("完成后发送").tag(true)
            Text("补充给当前任务").tag(false)
          }
          Picker("回复语言", selection: $language) {
            Text("跟随界面").tag("auto")
            Text("中文").tag("zh")
            Text("English").tag("en")
          }
          Toggle("默认收起计划", isOn: $collapsed)
          Toggle("显示内部纠错步骤", isOn: $detailed)
          Picker("审批超时", selection: $approvalTimeout) {
            Text("1 分钟").tag(60)
            Text("5 分钟").tag(300)
            Text("15 分钟").tag(900)
            Text("不超时").tag(0)
          }
          Stepper(
            "命令超时 · \(commandTimeout / 60) 分钟", value: $commandTimeout, in: 60...3600, step: 60)
        }.formStyle(.grouped).tabItem {
          Label("对话", systemImage: "bubble.left.and.text.bubble.right")
        }
        GitSettings(store: store).tabItem { Label("Git 密钥", systemImage: "key") }
        Permissions(store: store).tabItem { Label("权限与备份", systemImage: "lock.shield") }
        Form {
          Picker("外观", selection: $appearance) {
            Text("跟随系统").tag("system")
            Text("浅色").tag("light")
            Text("深色").tag("dark")
          }
          Toggle(
            "启动时要求 Touch ID",
            isOn: Binding(
              get: { biometric },
              set: { wanted in
                Task {
                  do {
                    if try await LAContext().evaluatePolicy(
                      .deviceOwnerAuthenticationWithBiometrics, localizedReason: "修改 BLS Work 解锁选项")
                    {
                      biometric = wanted
                      issue = ""
                    }
                  } catch { issue = error.localizedDescription }
                }
              }))
          Text(issue).foregroundStyle(.red)
        }.formStyle(.grouped).tabItem { Label("通用", systemImage: "gearshape") }
      }.padding()
    }
  }
}
struct ModelsSettings: View {
  let store: Workspace
  @State var name = ""
  @State var url = ""
  @State var model = ""
  @State var key = ""
  @State var id = ""
  @State var feedback = ""
  var body: some View {
    Form {
      Section("OpenAI 兼容服务") {
        Picker("配置", selection: $id) {
          Text("添加模型…").tag("")
          ForEach(store.providers) { p in Text(p.name).tag(p.id) }
        }.onChange(of: id) { _, v in
          let p = store.providers.first { $0.id == v }
          name = p?.name ?? ""
          url = p?.base_url ?? ""
          model = p?.model ?? ""
          key = ""
          feedback = ""
        }
        TextField("名称", text: $name)
        TextField("基础 URL", text: $url, prompt: Text("https://…/v1"))
        TextField("模型 ID", text: $model)
        SecureField("API 密钥", text: $key, prompt: Text("留空保留已有密钥"))
        HStack {
          Button("保存并设为默认") {
            Task {
              do {
                let request: Args = [
                  "id": id.isEmpty ? .null : .string(id), "name": .string(name),
                  "base_url": .string(url), "provider_kind": "openai_compatible",
                  "api_key": .string(key), "model": .string(model), "enabled": true,
                  "is_default": true, "timeout_seconds": 120, "max_output_tokens": 4096,
                ]
                let saved = try await store.runtime.call(
                  "ai_provider_save", ["request": .object(request)])
                key = ""
                try await store.refresh()
                id = saved["id"].text
                store.provider = id
                store.model = model
                feedback = "已保存"
              } catch { feedback = error.localizedDescription }
            }
          }.disabled(name.isEmpty || model.isEmpty || url.isEmpty)
          Button("测试连接") {
            Task {
              do {
                let check = try await store.runtime.call("ai_provider_test", ["id": .string(id)])
                feedback = check["ok"].flag ? "连接成功" : check["message"].text
              } catch { feedback = error.localizedDescription }
            }
          }.disabled(id.isEmpty)
        }
        Text(feedback).textSelection(.enabled)
      }
    }.formStyle(.grouped)
  }
}
struct GitSettings: View {
  let store: Workspace
  @State var sid = ""
  @State var repo = ""
  @State var username = ""
  @State var ssh = ""
  @State var token = ""
  @State var feedback = ""
  @State var grants = [JSON]()
  var body: some View {
    Form {
      Picker("服务器", selection: $sid) { ForEach(store.servers) { s in Text(s.name).tag(s.id) } }
      TextField("仓库", text: $repo)
      TextField("用户名", text: $username)
      TextField("远端 SSH 私钥路径", text: $ssh)
      SecureField("HTTPS 令牌", text: $token)
      Button("添加只读授权") {
        Task {
          do {
            let fields: Args = [
              "repository": .string(repo), "serverId": .string(sid), "username": .string(username),
              "sshKeyPath": ssh.isEmpty ? .null : .string(ssh), "token": .string(token),
              "allowPush": false,
            ]
            try await store.runtime.call("git_grant_save", ["draft": .object(fields)])
            token = ""
            await reload()
          } catch { feedback = error.localizedDescription }
        }
      }.disabled(sid.isEmpty || repo.isEmpty)
      Text(feedback)
      ForEach(grants.indices, id: \.self) { i in
        let g = grants[i]
        HStack {
          Text(g["repository"].text)
          Spacer()
          Button("测试") { act("test", g) }
          Button("撤销", role: .destructive) { act("delete", g) }
        }
      }
    }.formStyle(.grouped).task {
      sid = store.server?.id ?? store.servers.first?.id ?? ""
      await reload()
    }
  }
  func act(_ action: String, _ g: JSON) {
    Task {
      do {
        try await store.runtime.call("git_grant_" + action, ["id": g["id"]])
        await reload()
        feedback = "已完成"
      } catch { feedback = error.localizedDescription }
    }
  }
  func reload() async {
    do {
      grants = try await store.runtime.call("git_grant_list").list
      feedback = ""
    } catch { feedback = error.localizedDescription }
  }
}
struct Permissions: View {
  @Bindable var store: Workspace
  @AppStorage("skipWriteBackup") var skipWrite = false
  @AppStorage("skipDeleteBackup") var skipDelete = false
  @AppStorage("retention") var retention = 30
  @AppStorage("protected") var paths = ""
  @State var message = ""
  var body: some View {
    Form {
      Section("接下来的任务") {
        Picker("操作权限", selection: $store.permission) {
          Text("只读").tag("readonly")
          Text("按需确认").tag("ask")
          Text("完全访问").tag("full")
        }
        if store.permission == "full" { Text("普通写入将直接执行，严重操作仍按策略审批。").foregroundStyle(.orange) }
        TextField("受保护的绝对路径，每行一个", text: $paths, axis: .vertical).lineLimit(2...6)
      }
      Section("服务器文件备份") {
        Toggle("写入前备份", isOn: Binding(get: { !skipWrite }, set: { skipWrite = !$0 }))
        Toggle("删除前备份", isOn: Binding(get: { !skipDelete }, set: { skipDelete = !$0 }))
        Stepper("保留 \(retention) 天", value: $retention, in: 1...365)
      }
      Section("本机配置") {
        Button("导出配置…") {
          let p = NSSavePanel()
          p.nameFieldStringValue = "BLS-Work.json"
          guard p.runModal() == .OK, let url = p.url else { return }
          Task {
            do {
              try await store.runtime.call("backup_export", ["path": .string(url.path)])
              message = "已导出配置"
            } catch { message = error.localizedDescription }
          }
        }
        Text(message)
      }
    }.formStyle(.grouped)
  }
}
