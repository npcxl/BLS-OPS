import SwiftUI

struct ProviderPreset: Identifiable {
  var id: String, name: String, url: String, icon: String, keywords: String, models: [String],
    domestic: Bool
  // Same IDs, endpoints and editable model lists as src/workbench/ai-provider-presets.ts.
  static let all: [ProviderPreset] = [
    .init(
      id: "qwen", name: "阿里云百炼", url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
      icon: "bailian-color", keywords: "阿里 通义千问 千问 Qwen DashScope Bailian Alibaba",
      models: [
        "qwen-plus", "qwen-flash", "qwen-max", "qwen3.7-plus", "qwen3.8-flash", "qwen4-max",
        "deepseek-v4-pro-0813", "deepseek-v4.1-flash-1214", "kimi-k3.1-pro", "glm-5.4",
        "MiniMax/MiniMax-M4", "MiniMax/MiniMax-M3.1-Flash", "mimo-v2.6-pro-ultraspeed",
        "stepfun/step-5",
      ], domestic: true),
    .init(
      id: "deepseek", name: "DeepSeek", url: "https://api.deepseek.com/v1", icon: "deepseek-color",
      keywords: "深度求索", models: ["deepseek-flash", "deepseek-v4-pro", "deepseek-v4-flash"],
      domestic: true),
    .init(
      id: "doubao", name: "火山方舟 · 豆包", url: "https://ark.cn-beijing.volces.com/api/v3",
      icon: "doubao-color", keywords: "字节跳动 Doubao Volcengine",
      models: [
        "doubao-seed-2-1-pro-260915", "doubao-seed-2-1-lite-260915", "doubao-seed-2-2-turbo-261215",
      ], domestic: true),
    .init(
      id: "glm", name: "智谱 GLM", url: "https://open.bigmodel.cn/api/paas/v4", icon: "zhipu-color",
      keywords: "清言 BigModel", models: ["glm-5.4", "glm-5.3", "glm-5.3-flash", "glm-5.3-flashx"],
      domestic: true),
    .init(
      id: "kimi", name: "月之暗面 Kimi", url: "https://api.moonshot.cn/v1", icon: "kimi-color",
      keywords: "Moonshot", models: ["kimi-k3.1-pro", "kimi-k3.1-pro-highspeed"], domestic: true),
    .init(
      id: "mimo", name: "小米 MiMo", url: "https://api.xiaomimimo.com/v1", icon: "xiaomimimo",
      keywords: "Xiaomi", models: ["mimo-v2.6-pro", "mimo-v2.5-pro", "mimo-v2.5"], domestic: true),
    .init(
      id: "minimax", name: "MiniMax", url: "https://api.minimax.cn/v1", icon: "minimax-color",
      keywords: "稀宇科技 海螺",
      models: ["MiniMax-M4", "MiniMax-M4-Highspeed", "MiniMax-M3.1-Flash", "MiniMax-M3"],
      domestic: true),
    .init(
      id: "tokenhub", name: "腾讯 TokenHub", url: "https://tokenhub.tencentmaas.com/v1",
      icon: "tencentcloud-color", keywords: "腾讯云 混元 Hunyuan Tencent",
      models: ["hy4-flash", "hy4", "hy3"], domestic: true),
    .init(
      id: "hunyuan", name: "腾讯混元", url: "https://api.hunyuan.cloud.tencent.com/v1",
      icon: "hunyuan-color", keywords: "腾讯云 Hunyuan Tencent",
      models: ["hunyuan-turbos-latest", "hunyuan-t1-latest", "hunyuan-turbo", "hunyuan-lite"],
      domestic: true),
    .init(
      id: "qianfan", name: "百度千帆", url: "https://qianfan.baidubce.com/v2", icon: "baiducloud-color",
      keywords: "文心一言 文心 ERNIE Baidu Qianfan",
      models: ["ernie-5.0", "ernie-4.5-turbo-128k", "deepseek-v3"], domestic: true),
    .init(
      id: "stepfun", name: "阶跃星辰", url: "https://api.stepfun.com/v1", icon: "stepfun-color",
      keywords: "StepFun", models: ["step-3.5-flash", "step-3.7-flash"], domestic: true),
    .init(
      id: "siliconflow", name: "硅基流动", url: "https://api.siliconflow.cn/v1",
      icon: "siliconcloud-color", keywords: "SiliconFlow",
      models: [
        "deepseek-ai/DeepSeek-V4-Flash", "deepseek-ai/DeepSeek-V4-Pro",
        "Qwen/Qwen3-Coder-480B-A35B-Instruct",
      ], domestic: true),
    .init(
      id: "openai-gpt", name: "OpenAI", url: "https://api.openai.com/v1", icon: "openai",
      keywords: "", models: ["gpt-6.2-sol", "gpt-6.1-terra", "gpt-6-luna"], domestic: false),
    .init(
      id: "claude", name: "Anthropic Claude", url: "https://api.anthropic.com/v1",
      icon: "claude-color", keywords: "",
      models: ["claude-sonnet-5-5", "claude-opus-5-5", "claude-haiku-5-5"], domestic: false),
    .init(
      id: "gemini", name: "Gemini", url: "https://generativelanguage.googleapis.com/v1beta/openai",
      icon: "gemini-color", keywords: "", models: ["gemini-4-hydrogen", "gemini-4-neon"],
      domestic: false),
    .init(
      id: "openrouter", name: "OpenRouter", url: "https://openrouter.ai/api/v1",
      icon: "openrouter-color", keywords: "",
      models: ["deepseek/deepseek-v4-pro", "deepseek/deepseek-v4.1-flash-1214"], domestic: false),
    .init(
      id: "opencode", name: "OpenCode", url: "https://opencode.ai/inference/openai/v1",
      icon: "opencode", keywords: "", models: [], domestic: false),
    .init(
      id: "groq", name: "Groq", url: "https://api.groq.com/openai/v1", icon: "groq", keywords: "",
      models: ["llama-3.3-70b-versatile", "llama-3.1-8b-instant"], domestic: false),
  ]
}

struct ProviderBadge: View {
  let icon: String
  var size: CGFloat = 22
  var body: some View {
    let url = Bundle.main.url(forResource: icon, withExtension: "svg", subdirectory: "ai-logos")
    #if SWIFT_PACKAGE
      let path =
        url
        ?? URL(fileURLWithPath: #filePath).deletingLastPathComponent().appending(
          path: "../../../src/assets/ai-logos"
        ).appending(path: icon + ".svg")
    #else
      let path = url
    #endif
    Group {
      if let asset = (path as URL?).flatMap({ NSImage(contentsOf: $0) }) {
        Image(nsImage: asset).resizable().renderingMode(
          ["openai", "opencode", "groq", "xiaomimimo"].contains(icon) ? .template : .original
        ).scaledToFit()
      } else {
        Image(systemName: "cpu")
      }
    }.frame(width: size, height: size)
  }
}

struct ProviderLibrary: View {
  let store: Workspace
  @State private var category: Int?
  @State private var query = ""
  @State private var form = false
  @State private var preset: ProviderPreset?
  @State private var existing = ""
  @State private var free = [String: [String]]()
  @State private var issues = [String: String]()
  @State private var busy = false
  var presets: [ProviderPreset] { ProviderPreset.all.filter { !$0.models.isEmpty } }
  var selectedCategory: Int { category ?? (store.providers.isEmpty ? 1 : 0) }
  var body: some View {
    let connected = store.providers.filter { matches([$0.name, $0.model, $0.base_url]) }
    let suggested = presets.filter(matchesPreset)
    VStack(alignment: .leading, spacing: 14) {
      HStack {
        Text("AI 模型").font(.headline)
        Spacer()
        Button("添加模型", systemImage: "plus") { open(nil) }
      }
      HStack {
        Picker(
          "提供商",
          selection: Binding(
            get: { selectedCategory },
            set: {
              category = $0
              query = ""
            })
        ) {
          Text("已接入  \(store.providers.count)").tag(0)
          Text("预设  \(presets.count)").tag(1)
          Text("当前免费  \(free.values.reduce(0){$0+$1.count})").tag(2)
        }.pickerStyle(.menu).labelsHidden().fixedSize()
        if category == 2 {
          Button("刷新", systemImage: "arrow.clockwise") { Task { await reload() } }.disabled(busy)
        } else if selectedCategory == 1 {
          Text("选择服务商，只需填写 API Key").font(.callout)
        }
        Spacer()
        WorkSearchField("搜索服务商或型号", text: $query).frame(maxWidth: 235)
      }
      ScrollView {
        VStack(alignment: .leading, spacing: 12) {
          switch selectedCategory {
          case 0:
            ForEach(connected) { provider in
              Button {
                open(nil, provider.id)
              } label: {
                HStack {
                  ProviderBadge(
                    icon: ProviderPreset.all.first { $0.url == provider.base_url }?.icon ?? "")
                  Text(provider.name)
                  Text(provider.model).foregroundStyle(.secondary)
                  Spacer()
                  if provider.is_default { Text("默认").foregroundStyle(.secondary) }
                  Image(systemName: "chevron.right").foregroundStyle(.secondary).imageScale(.small)
                }.padding(.horizontal, 10).padding(.vertical, 8)
              }.buttonStyle(WorkHoverCardButtonStyle(cornerRadius: 10, fillOpacity: 0.035))
            }
          case 1:
            group("国内服务商", suggested.filter(\.domestic))
            group("其他服务商", suggested.filter { !$0.domestic })
          default:
            if busy { ProgressView().controlSize(.small) }
            ForEach(ProviderPreset.all.filter { ["openrouter", "opencode"].contains($0.id) }) {
              source in
              if let issue = issues[source.id] {
                Text(source.name + " · " + issue).foregroundStyle(.secondary).textSelection(
                  .enabled)
              }
              let models = (free[source.id] ?? []).map { model in
                var item = source
                item.models = [model]
                item.id += "/" + model
                return item
              }
              group(source.name, models.filter(matchesPreset))
            }
          }
        }.frame(maxWidth: .infinity, alignment: .leading)
      }.overlay {
        if selectedCategory == 0 && store.providers.isEmpty {
          ContentUnavailableView("还没有接入模型", systemImage: "cpu")
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if (selectedCategory == 0 && connected.isEmpty)
          || (selectedCategory == 1 && suggested.isEmpty)
        {
          ContentUnavailableView.search(text: query)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
      }
    }.padding(.horizontal, 22).padding(.top, 18)
      .task {
        await loadCachedFree()
        while !Task.isCancelled {
          await reload()
          try? await Task.sleep(for: .seconds(1800))
        }
      }
      .sheet(isPresented: $form) {
        VStack {
          HStack {
            Text(existing.isEmpty ? "添加模型" : "编辑模型").font(.title3)
            Spacer()
            Button("完成") { form = false }.keyboardShortcut(.cancelAction)
          }.padding(.horizontal)
          ModelsSettings(store: store, preset: preset, existing: existing)
        }.frame(width: 580, height: 490).padding(18)
      }
  }
  func matches(_ values: [String]) -> Bool {
    query.isEmpty || values.contains { $0.localizedCaseInsensitiveContains(query) }
  }
  func matchesPreset(_ item: ProviderPreset) -> Bool {
    matches([item.name, item.id, item.keywords, item.url] + item.models)
  }
  @ViewBuilder func group(_ title: String, _ visible: [ProviderPreset]) -> some View {
    if !visible.isEmpty {
      Text(title).font(.callout).foregroundStyle(.secondary)
      LazyVGrid(columns: [GridItem(.adaptive(minimum: 190), spacing: 10)], spacing: 10) {
        ForEach(visible) { item in
          Button {
            open(item)
          } label: {
            HStack(spacing: 10) {
              ProviderBadge(icon: item.icon)
              VStack(alignment: .leading, spacing: 4) {
                Text(item.name).fontWeight(.medium).lineLimit(1)
                Text(item.models.first ?? "").foregroundStyle(.secondary).font(.callout).lineLimit(
                  1
                ).truncationMode(.middle)
              }
              Spacer(minLength: 0)
              Image(systemName: "chevron.right").foregroundStyle(.secondary).imageScale(.small)
            }.padding(.horizontal, 10).frame(maxWidth: .infinity, minHeight: 52)
          }
          .buttonStyle(WorkHoverCardButtonStyle(cornerRadius: 10, fillOpacity: 0.04))
          .help(item.models.joined(separator: " · "))
        }
      }
    }
  }
  func open(_ item: ProviderPreset?, _ id: String = "") {
    preset = item
    existing = id
    form = true
  }
  func loadCachedFree() async {
    guard let rows = try? await store.runtime.call("ai_free_models_cached", [:]) else { return }
    for row in rows.list {
      let source = row["source"].text
      let ids = row["model_ids"].list.map(\.text).filter { !$0.isEmpty }
      if !source.isEmpty && !ids.isEmpty {
        var seen = Set<String>()
        free[source] = ids.filter { seen.insert($0).inserted }
      }
    }
  }
  func reload() async {
    guard !busy else { return }
    busy = true
    defer { busy = false }
    issues.removeAll()
    for id in ["openrouter", "opencode"] {
      guard !Task.isCancelled else { return }
      do {
        let entry = try await store.runtime.call("ai_free_models_refresh", ["source": .string(id)])
        let list = entry["model_ids"].list
        var seen = Set<String>()
        let ids = list.map(\.text).filter { !$0.isEmpty && seen.insert($0).inserted }
        if !ids.isEmpty { free[id] = ids }
      } catch {
        if (free[id] ?? []).isEmpty { issues[id] = error.localizedDescription }
      }
    }
  }
}
