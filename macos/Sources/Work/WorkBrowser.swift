import SwiftUI
import WebKit

enum WorkAddress {
  static func allowed(_ url: URL) -> Bool {
    guard let scheme = url.scheme?.lowercased(), ["http", "https"].contains(scheme),
      let host = url.host, !host.isEmpty, url.user == nil, url.password == nil,
      url.port.map({ (0...65535).contains($0) }) ?? true
    else { return false }
    return true
  }
  static func normalize(_ raw: String, selection: Bool = false) -> URL? {
    var value = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    if selection {
      value = value.replacingOccurrences(
        of: #"[，。；！？、）》」】”’]+$"#, with: "", options: .regularExpression)
    }
    guard let head = value.first, !"/?#".contains(head),
      !value.contains(where: {
        $0.isWhitespace || $0.asciiValue.map { $0 < 32 || $0 == 96 } == true
          || "\\<>\"".contains($0)
      })
    else { return nil }
    func matches(_ pattern: String) -> Bool {
      value.range(of: pattern, options: [.regularExpression, .caseInsensitive]) != nil
    }
    let explicit = matches(#"^https?://"#)
    if !explicit {
      if selection
        && !matches(
          #"^(?:localhost|(?:[a-z\d-]+\.)+[a-z]{2,63}|(?:\d{1,3}\.){3}\d{1,3})(?::\d+)?(?:[/?#]|$)"#
        )
      {
        return nil
      }
      if matches(#"^[a-z][a-z\d+.-]*:"#)
        && !matches(#"^(?:localhost|[^:/?#]+\.[^:/?#]+):\d+(?=[/?#]|$)"#)
      {
        return nil
      }
    }
    guard var parts = URLComponents(string: explicit ? value : "https://" + value) else {
      return nil
    }
    if parts.path.isEmpty { parts.path = "/" }
    guard let result = parts.url, allowed(result) else { return nil }
    return result
  }
}

extension Workspace {
  func browserTab(_ scope: String) -> WorkBrowserTab {
    if let tab = browserTabs[scope] { return tab }
    let tab = WorkBrowserTab()
    browserTabs[scope] = tab
    return tab
  }
  func openBrowser(_ url: URL) {
    guard WorkAddress.allowed(url) else { return }
    browserURLs[selected] = url
    browserTabs[selected]?.open(url)
    inspect(.browser)
  }
}

// One isolated view per tab. Detaching the view never reloads its page.
@MainActor @Observable final class WorkBrowserTab: NSObject, WKNavigationDelegate {
  @ObservationIgnored let view: WKWebView
  @ObservationIgnored private var current: WKNavigation?
  @ObservationIgnored private var timeout: Task<Void, Never>?
  private(set) var requested: URL?
  private(set) var displayed: URL?
  var address = ""
  var editing = false
  var loading = false
  var back = false
  var forward = false
  var error = ""
  override init() {
    let config = WKWebViewConfiguration()
    config.websiteDataStore = .nonPersistent()
    view = WKWebView(frame: .zero, configuration: config)
    super.init()
    view.navigationDelegate = self
    view.allowsBackForwardNavigationGestures = true
  }
  func open(_ url: URL) {
    guard WorkAddress.allowed(url) else { return }
    requested = url
    editing = false
    address = url.absoluteString
    track(view.load(URLRequest(url: url)))
  }
  func refresh() {
    if let requested, !error.isEmpty || view.url == nil {
      open(requested)
    } else {
      editing = false
      track(view.reload())
    }
  }
  func move(backwards: Bool) {
    editing = false
    track(backwards ? view.goBack() : view.goForward())
  }
  func close() {
    timeout?.cancel()
    view.navigationDelegate = nil
    view.stopLoading()
    current = nil
    loading = false
  }
  private func track(_ navigation: WKNavigation?) {
    guard let navigation else { return }
    current = navigation
    loading = true
    error = ""
    timeout?.cancel()
    timeout = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(30)) } catch { return }
      if self?.loading == true { self?.error = "网页仍未报告加载完成，可刷新重试。" }
    }
  }
  func webView(
    _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
    decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void
  ) {
    guard let url = action.request.url, WorkAddress.allowed(url) else {
      decisionHandler(.cancel)
      return
    }
    if action.targetFrame == nil {
      decisionHandler(.cancel)
      if action.navigationType == .linkActivated { open(url) }
      return
    }
    decisionHandler(.allow)
  }
  func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
    track(navigation)
  }
  private func updateLocation() {
    back = view.canGoBack
    forward = view.canGoForward
    if let url = view.url, WorkAddress.allowed(url) {
      displayed = url
      requested = url
      if !editing { address = url.absoluteString }
    }
  }
  func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
    if current === navigation { updateLocation() }
  }
  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    guard current === navigation else { return }
    timeout?.cancel()
    loading = false
    error = ""
    updateLocation()
  }
  func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError cause: Error) {
    guard current === navigation else { return }
    timeout?.cancel()
    loading = false
    if (cause as NSError).code != NSURLErrorCancelled { error = cause.localizedDescription }
    back = view.canGoBack
    forward = view.canGoForward
  }
  func webView(
    _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
    withError cause: Error
  ) {
    self.webView(webView, didFail: navigation, withError: cause)
  }
  func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    loading = false
    error = "网页进程已退出，请刷新重试。"
    timeout?.cancel()
  }
}

struct BrowserPreview: View {
  let store: Workspace
  let scope: String
  @Bindable var tab: WorkBrowserTab
  init(store: Workspace) {
    self.store = store
    scope = store.toolScope
    tab = store.browserTab(store.toolScope)
  }
  var body: some View {
    VStack(spacing: 0) {
      HStack(spacing: 5) {
        Button("后退", systemImage: "chevron.left") { tab.move(backwards: true) }
          .disabled(!tab.back).help("后退")
        Button("前进", systemImage: "chevron.right") { tab.move(backwards: false) }
          .disabled(!tab.forward).help("前进")
        Button("刷新", systemImage: "arrow.clockwise") { tab.refresh() }
          .disabled(tab.requested == nil).help("刷新")
        TextField(
          "输入网址，回车打开",
          text: Binding(
            get: { tab.address },
            set: {
              tab.address = $0
              tab.editing = true
            })
        )
        .textFieldStyle(.roundedBorder).onSubmit { navigate() }.accessibilityLabel("浏览器地址")
        Button("打开", systemImage: "arrow.right") { navigate() }.help("打开网址")
        Button("在默认浏览器中打开", systemImage: "safari") {
          if let url = tab.displayed ?? tab.requested, !NSWorkspace.shared.open(url) {
            tab.error = "无法打开默认浏览器"
          }
        }.disabled(tab.requested == nil).help("在默认浏览器中打开")
      }.labelStyle(.iconOnly).buttonStyle(.borderless).padding(10)
      if tab.loading { ProgressView().progressViewStyle(.linear) }
      if !tab.error.isEmpty { WorkIssue(tab.error).padding(8) }
      if tab.requested != nil {
        BrowserSurface(view: tab.view)
      } else {
        ContentUnavailableView("输入网址或从「+ 新标签页」打开页面", systemImage: "globe")
          .frame(maxWidth: .infinity, maxHeight: .infinity)
      }
    }.onAppear {
      if tab.requested == nil, let target = store.browserURLs[scope] { tab.open(target) }
    }
  }
  private func navigate() {
    guard let url = WorkAddress.normalize(tab.address) else {
      tab.error = "请输入有效的 HTTP 或 HTTPS 网址。"
      return
    }
    store.browserURLs[scope] = url
    tab.open(url)
  }
}

private struct BrowserSurface: NSViewRepresentable {
  let view: WKWebView
  func makeNSView(context: Context) -> WKWebView { view }
  func updateNSView(_ v: WKWebView, context: Context) {}
}
