import AppKit

/// AppKit asks for validation immediately before dispatching a shortcut.
/// This also covers opening the first chat and returning from a sheet.
@MainActor final class WorkMenu: NSObject, NSMenuItemValidation {
  weak var workspace: Workspace?
  private let root = NSMenuItem()
  private enum Command: Int {
    case search = 1
    case history, inspector, pin, appearance, language
  }

  func bind(_ store: Workspace) {
    workspace = store
    if root.submenu == nil {
      let items = NSMenu(title: "工作")
      root.submenu = items
      root.title = items.title
      add("全局搜索", .search, to: items, key: "k")
      add("历史与产物", .history, to: items, key: "f")
      add("切换右栏", .inspector, to: items, key: "i", flags: [.option, .command])
      add("窗口置顶", .pin, to: items)
      items.addItem(.separator())
      addOptions(
        "外观", .appearance, to: items, values: [("跟随系统", "system"), ("浅色", "light"), ("深色", "dark")])
      addOptions(
        "回复语言", .language, to: items, values: [("跟随界面", "auto"), ("中文", "zh"), ("English", "en")])
      NotificationCenter.default.addObserver(
        self, selector: #selector(install(_:)), name: NSWindow.didBecomeKeyNotification, object: nil
      )
    }
    install()
  }
  @objc private func install(_ notice: Notification? = nil) {
    guard let main = NSApp.mainMenu, root.menu !== main else { return }
    root.menu?.removeItem(root)
    let index =
      main.items.firstIndex(where: { $0.submenu === NSApp.windowsMenu }) ?? main.items.count
    main.insertItem(root, at: index)
  }
  private func add(
    _ title: String, _ command: Command, to menu: NSMenu, key: String = "",
    flags: NSEvent.ModifierFlags = [.command], value: String? = nil
  ) {
    let item = menu.addItem(
      withTitle: title, action: #selector(performAction(_:)), keyEquivalent: key)
    item.tag = command.rawValue
    item.target = self
    item.keyEquivalentModifierMask = flags
    item.representedObject = value
  }
  private func addOptions(
    _ title: String, _ command: Command, to menu: NSMenu, values: [(String, String)]
  ) {
    let options = NSMenu(title: title)
    menu.addItem(withTitle: title, action: nil, keyEquivalent: "").submenu = options
    for (label, value) in values { add(label, command, to: options, value: value) }
  }
  func validateMenuItem(_ item: NSMenuItem) -> Bool {
    guard let command = Command(rawValue: item.tag), let workspace else { return false }
    if command == .appearance || command == .language {
      let key = command == .appearance ? "appearance" : "replyLanguage"
      let fallback = command == .appearance ? "system" : "auto"
      let current = UserDefaults.standard.string(forKey: key) ?? fallback
      item.state = (item.representedObject as? String) == current ? .on : .off
      return true
    }
    let state = WorkCommandState(workspace)
    if command == .pin { item.title = state.pinned ? "取消置顶" : "窗口置顶" }
    guard state.available, let window = workspace.messageWindow, window.isKeyWindow,
      window.attachedSheet == nil
    else { return false }
    return command == .search || command == .pin || state.hasChat
  }
  @objc private func performAction(_ item: NSMenuItem) {
    guard validateMenuItem(item), let workspace, let command = Command(rawValue: item.tag) else {
      return
    }
    switch command {
    case .search: workspace.search = true
    case .history: workspace.history = true
    case .inspector: workspace.toggleInspector()
    case .pin: workspace.togglePinnedWindow()
    case .appearance, .language:
      guard let value = item.representedObject as? String else { return }
      UserDefaults.standard.set(
        value, forKey: command == .appearance ? "appearance" : "replyLanguage")
      if command == .appearance { applyWorkAppearance(value) }
    }
  }
}
