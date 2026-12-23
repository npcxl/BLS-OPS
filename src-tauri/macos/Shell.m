#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#import <Quartz/Quartz.h>
#import <QuartzCore/QuartzCore.h>


typedef void (*Action)(const char *);
static Action sendAction;
static void emitOps(NSString *value) { if (value && sendAction) sendAction(value.UTF8String); }
static NSImage *symbol(NSString *name, NSString *text) {
    if (@available(macOS 11, *)) return [NSImage imageWithSystemSymbolName:name accessibilityDescription:text];
    return nil;
}
static BOOL hasNativeGlass(BOOL transparent) {
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
    if (@available(macOS 26, *)) {
        return transparent && !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceTransparency;
    }
#endif
    return NO;
}
static NSView *material(NSView *content, CGFloat radius, BOOL transparent) {
    NSView *v = content;
    if (transparent && !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceTransparency) {
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
        if (@available(macOS 26, *)) {
            NSGlassEffectView *g = [[NSGlassEffectView alloc] initWithFrame:content.frame];
            g.contentView = content;
            return g;
        }
#endif
        NSVisualEffectView *effect = [[NSVisualEffectView alloc] initWithFrame:content.frame];
        effect.material = radius >= 14 ? NSVisualEffectMaterialPopover : NSVisualEffectMaterialSidebar;
        effect.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        effect.state = NSVisualEffectStateFollowsWindowActiveState;
        [effect addSubview:content];
        v = effect;
    }
    return v;
}

#import "Rail.h"
#import "System.h"
#import "Promise.h"
#import "Search.h"
#import "Selection.h"
#import "Inputs.h"
#import "CreationSheet.h"

@interface OpsPanel : NSPanel
@end
@implementation OpsPanel
- (BOOL)canBecomeKeyWindow { return YES; }
@end
#import "Pickers.h"
#import "FindBar.h"
#import "Preferences.h"
#import "HotKey.h"
@interface OpsShell : NSObject <NSToolbarDelegate,NSSearchFieldDelegate,NSTableViewDataSource,NSTableViewDelegate,NSWindowDelegate,NSMenuDelegate>
@property(weak) NSWindow *window;
@property(strong) OpsRail *rail;
@property(strong) OpsFindBar *find;
@property(strong) NSMutableDictionary<NSString *, NSSegmentedControl *> *segmentControls;
@property(strong) NSMutableDictionary<NSString *, NSView *> *segmentHosts;
@property(strong) OpsSelectionMenu *selection;
@property(strong) NSStatusItem *status;
@property(copy) NSDictionary *state, *monitor;
@property(strong) NSPanel *panel, *preview;
@property(strong) NSPopover *banner, *picker;
@property(strong) NSTimer *bannerTimer;
@property(strong) NSSearchField *field;
@property(strong) NSTextField *countLabel, *emptyLabel;
@property(strong) NSTableView *table;
@property(copy) NSArray *results, *catalog;
@property(copy) NSString *searchToken;
@property NSUInteger revision;
@property BOOL waiting, pendingEnter;
@property(strong) NSMutableArray *recent;
@property(weak) NSResponder *previous;
@property(strong) NSURL *cache;
@property(strong) QLPreviewView *quick;
@property(strong) NSMutableDictionary<NSString *,NSView *> *surfaces;
@property(strong) NSMenu *appMenu, *viewMenu, *goMenu;
@property(copy) NSDictionary *frames;
@property BOOL paused;
@property BOOL ready;
@property BOOL prepared;
@property(copy) NSString *layoutID;
@property BOOL zh;
@property BOOL globalPalette;
@property(strong) OpsPreferences *preferences;
@property(strong) NSPopover *assistant;
@property(strong) NSTextView *overview;
@property(strong) NSPopUpButton *reviews;
@property(strong) NSButton *grant, *reject;
@property BOOL authorizing;
@property(strong) NSMenu *help;
@property(strong) NSFont *font;
@property(weak) id oldFontTarget;
@property SEL oldFontAction;
@property(strong) NSMutableDictionary *layouts;
@property BOOL glass;

@property(strong) NSProgressIndicator *progress;

- (NSMenuItem *)item:(NSString *)key label:(NSString *)title;
- (void)prepareWindow;
- (void)updateToolbar;
- (void)refreshAppearance;
- (void)closeSearch;
- (void)closePreview;
@end
static OpsShell *shell;
#import "Dock.h"
#import "WebSheet.h"

@implementation OpsShell
#include "Segments.h"
- (NSString *)text:(NSString *)en zh:(NSString *)zh { return _zh ? zh : en; }
- (NSDictionary *)labels {
    return _zh ? @{@"mode":@"模式",@"work":@"超能模式",@"ops":@"运维工作台",@"search":@"全局搜索",@"new":@"新建任务",@"theme":@"外观",@"language":@"语言",
        @"pin":@"窗口置顶",@"panel":@"右侧面板",@"history":@"任务历史",@"sidebar":@"侧边栏",@"settings":@"设置",
        @"show":@"打开主窗口",@"quit":@"退出 OPS",@"ssh":@"新建 SSH 连接",@"monitor":@"服务监控",
        @"security":@"安全中心",@"automations":@"自动化任务",@"chat":@"快速对话",@"pause":_paused?@"恢复菜单栏更新":@"暂停菜单栏更新",
        @"glass":@"透明效果",@"notify":@"任务通知",@"share":@"共享所选文本"}
      : @{@"mode":@"Mode",@"work":@"Work Mode",@"ops":@"OPS Workbench",@"search":@"Global Search",@"new":@"New Task",@"theme":@"Appearance",@"language":@"Language",
        @"pin":@"Always on Top",@"panel":@"Right Panel",@"history":@"Task History",@"sidebar":@"Sidebar",@"settings":@"Settings",
        @"show":@"Open Window",@"quit":@"Quit OPS",@"ssh":@"New SSH Connection",@"monitor":@"Service Monitor",
        @"security":@"Security Center",@"automations":@"Automations",@"chat":@"Quick Chat",@"pause":_paused?@"Resume Menu Updates":@"Pause Menu Updates",
        @"glass":@"Transparency",@"notify":@"Task Notifications",@"share":@"Share Selection"};
}
- (NSImage *)icon:(NSString *)key {
    NSDictionary *names = @{@"search":@"magnifyingglass",@"new":@"square.and.pencil",@"theme":@"circle.lefthalf.filled",
        @"language":@"globe",@"pin":[_state[@"pin"] boolValue]?@"pin.fill":@"pin",@"panel":@"sidebar.right",
        @"history":@"clock.arrow.circlepath",@"sidebar":@"sidebar.left",@"settings":@"gearshape",
        @"work":@"sparkles",@"ops":@"macwindow.on.rectangle",
        @"ssh":@"terminal",@"monitor":@"waveform.path.ecg",@"security":@"shield.lefthalf.filled",
        @"automations":@"clock.arrow.circlepath",@"chat":@"bubble.left.and.bubble.right",@"share":@"square.and.arrow.up"};
    return names[key] ? symbol(names[key],self.labels[key]) : nil;
}
- (void)act:(id)sender {
    NSString *key = [sender isKindOfClass:NSMenuItem.class] ? [sender representedObject] : [sender identifier];
    if ([@[@"back",@"forward",@"closeTab",@"create"] containsObject:key] &&
        (NSApp.keyWindow != _window || _window.attachedSheet || _panel)) {
        if ([key isEqual:@"closeTab"] && NSApp.keyWindow != _window) [NSApp.keyWindow performClose:nil];
        return;
    }
    if ([key isEqual:@"help"]) {
        [NSWorkspace.sharedWorkspace openURL:[NSURL URLWithString:@"https://github.com/npcxl/BLS-OPS"]];
        return;
    }
    if ([key isEqual:@"customize"]) { [_window.toolbar runCustomizationPalette:nil]; return; }
    if ([key isEqual:@"shortcut"]) {
        if (opsKey) opsStopShortcut();
        else if (!opsStartShortcut()) {
            NSAlert *alert = [NSAlert new];
            alert.messageText = _zh ? @"快捷键已被占用" : @"Shortcut unavailable";
            [alert beginSheetModalForWindow:_window completionHandler:nil];
        }
        [NSUserDefaults.standardUserDefaults setBool:opsKey != NULL forKey:@"OpsGlobalPalette"];
        [self updateToolbar];
        return;
    }
    if ([key isEqual:@"protect"]) {
        NSUserDefaults *defaults = NSUserDefaults.standardUserDefaults;
        BOOL enabled = [defaults boolForKey:protectionKey];
        verifyOwner(_zh, ^(BOOL ok){
            if (ok) [defaults setBool:!enabled forKey:protectionKey];
            else emitOps(@"authFailed");
            [self updateToolbar];
        });
        return;
    }
    if ([key isEqual:@"pause"]) { _paused = !_paused; return; }
    if ([key isEqual:@"quit"]) { emitOps(key); return; }
    if ([key isEqual:@"fullscreen"]) { [_window toggleFullScreen:nil]; return; }
    if ([key isEqual:@"show"] || [key hasPrefix:@"go:"] || [@[@"chat",@"monitor",@"ssh",@"security",@"automations",@"new",@"search",@"settings",@"work",@"ops"] containsObject:key]) emitOps(@"show");
    if ([key isEqual:@"show"]) return;
    if ([key isEqual:@"pin"]) {
        _window.level = _window.level == NSFloatingWindowLevel ? NSNormalWindowLevel : NSFloatingWindowLevel;
        key = _window.level == NSFloatingWindowLevel ? @"pin:on" : @"pin:off";
    }
    if ([key isEqual:@"mode"]) {
        key = [sender selectedSegment] == 0 ? @"work" : @"ops";
        [sender setSelectedSegment:[_state[@"work"] boolValue] ? 0 : 1];
    } else if ([key isEqual:@"panel"]) {
        if ([sender isKindOfClass:NSButton.class]) [(NSButton *)sender setState:[_state[key] boolValue]];
    }
    emitOps(key);
}
- (NSMenuItem *)item:(NSString *)key label:(NSString *)title {
    NSMenuItem *i = [[NSMenuItem alloc] initWithTitle:title ?: self.labels[key] action:@selector(act:) keyEquivalent:@""];
    i.representedObject = key;
    i.target = self;
    i.image = [self icon:key];
    return i;
}
- (NSArray *)toolbarDefaultItemIdentifiers:(NSToolbar *)bar {
    BOOL isWork = [_state[@"work"] boolValue];
    NSMutableArray *ids = [NSMutableArray arrayWithObject:@"mode"];
    [ids addObjectsFromArray:@[NSToolbarFlexibleSpaceItemIdentifier, @"theme", NSToolbarSpaceItemIdentifier, @"language", NSToolbarSpaceItemIdentifier, @"search", @"pin"]];
    if (!isWork) [ids addObject:@"ssh"];
    if ([_state[@"hasPanel"] boolValue]) [ids addObject:@"panel"];
    if (isWork) [ids addObject:@"history"];
    return ids;
}
- (NSArray *)toolbarAllowedItemIdentifiers:(NSToolbar *)bar {
    NSMutableArray *allowed = [[self toolbarDefaultItemIdentifiers:bar] mutableCopy];
    [allowed addObjectsFromArray:@[@"new",@"settings"]];
    return [NSOrderedSet orderedSetWithArray:allowed].array;
}
- (NSToolbarItem *)toolbar:(NSToolbar *)bar itemForItemIdentifier:(NSString *)key willBeInsertedIntoToolbar:(BOOL)insert {
    if ([key isEqual:@"sidebar"]) return nil; // Ignore legacy autosaved toolbar items.
    Class type = ([key isEqual:@"theme"] || [key isEqual:@"language"]) ? NSMenuToolbarItem.class : NSToolbarItem.class;
    NSToolbarItem *item = [[type alloc] initWithItemIdentifier:key];
    item.autovalidates = NO;
    [self configure:item];
    return item;
}
- (NSImage *)toolbarIcon:(NSString *)key {
    NSImage *img = [self icon:key];
    if (!img) return nil;
    if (@available(macOS 11, *)) {
        NSImageSymbolConfiguration *cfg = [NSImageSymbolConfiguration configurationWithPointSize:12.5 weight:NSFontWeightRegular];
        return [img imageWithSymbolConfiguration:cfg] ?: img;
    }
    return img;
}
- (void)configure:(NSToolbarItem *)item {
    NSString *key = item.itemIdentifier;
    NSString *label = self.labels[key];
    if (!label) return;
    item.label = item.paletteLabel = item.toolTip = label;
    item.enabled = ![key isEqual:@"panel"] || [_state[@"hasPanel"] boolValue];
    if ([key isEqual:@"mode"]) {
        NSSegmentedControl *control = [self updateSwitch:(id)item.view labels:@[@"Work", @"OPS"]
                                             identifier:key selected:[_state[@"work"] boolValue] ? 0 : 1];
        if (item.view != control) item.view = control;
        return;
    }
    if ([item isKindOfClass:NSMenuToolbarItem.class]) {
        NSMenuToolbarItem *dropdown = (NSMenuToolbarItem *)item;
        dropdown.bordered = YES;
        dropdown.showsIndicator = YES;
        dropdown.image = [self toolbarIcon:key];
        NSMenu *menu = [[NSMenu alloc] initWithTitle:label];
        NSArray *options = [key isEqual:@"theme"] ? @[@[@"system",_zh?@"跟随系统":@"System"],@[@"light",_zh?@"浅色":@"Light"],@[@"dark",_zh?@"深色":@"Dark"]] : _state[@"languages"];
        for (NSArray *pair in options) {
            NSMenuItem *i = [self item:[NSString stringWithFormat:@"%@:%@",key,pair[0]] label:pair[1]];
            i.state = [_state[key] isEqual:pair[0]];
            [menu addItem:i];
        }
        dropdown.menu = menu;
        return;
    }
    NSButton *button = (id)item.view;
    NSImage *icon = [self toolbarIcon:key];
    BOOL toggle = [@[@"panel",@"pin"] containsObject:key];
    if (!button) {
        button = icon ? [NSButton buttonWithImage:icon target:self action:@selector(act:)] :
            [NSButton buttonWithTitle:label target:self action:@selector(act:)];
        button.controlSize = NSControlSizeSmall;
        button.font = [NSFont systemFontOfSize:11 weight:NSFontWeightMedium];
        button.identifier = key;
        if (toggle) [button setButtonType:NSButtonTypePushOnPushOff];
        [button sizeToFit];
        item.view = button;
    } else if (icon) button.image = icon;
    else button.title = label;
    if (![button.toolTip isEqual:label]) button.toolTip = label;
    button.enabled = item.enabled;
    if (toggle) button.state = [_state[key] boolValue];
}
- (void)prepareWindow {
    if (_prepared || !_window) return;
    _prepared = YES;
    BOOL fullScreen = (_window.styleMask & NSWindowStyleMaskFullScreen) != 0;
    _window.styleMask &= ~NSWindowStyleMaskFullSizeContentView;
    // 透明标题栏配合 NSTitlebarSeparatorStyleNone，彻底去掉顶部标题栏底下的系统分隔线。
    _window.titlebarAppearsTransparent = YES;
    if (!_window.toolbar) _window.titleVisibility = NSWindowTitleHidden;
    if (@available(macOS 11,*)) {
        _window.toolbarStyle = NSWindowToolbarStyleUnifiedCompact;
        _window.titlebarSeparatorStyle = NSTitlebarSeparatorStyleNone;
    }
    if (!_window.toolbar) {
        NSToolbar *bar = [[NSToolbar alloc] initWithIdentifier:@"com.bls.ops.toolbar.compact"];
        bar.delegate = self;
        bar.displayMode = NSToolbarDisplayModeIconOnly;
        bar.allowsUserCustomization = YES;
        bar.autosavesConfiguration = NO;
        _window.toolbar = bar;
    }
    // 在首帧绘制前一次性恢复并钳制窗口尺寸，避免先以默认尺寸闪现再突然放大。
    if (!fullScreen && NSApp.activationPolicy != NSApplicationActivationPolicyProhibited) {
        NSString *key = [NSString stringWithFormat:@"OPSMain-%@",NSBundle.mainBundle.bundleIdentifier ?: @"dev"];
        [_window setFrameUsingName:key];
        NSRect frame = _window.frame;
        if (_window.screen) {
            NSRect visible = _window.screen.visibleFrame;
            CGFloat minW = MAX(980, _window.minSize.width);
            CGFloat minH = MAX(620, _window.minSize.height);
            frame.size.width = MIN(MAX(frame.size.width, minW), NSWidth(visible));
            frame.size.height = MIN(MAX(frame.size.height, minH), NSHeight(visible));
            frame.origin.x = MAX(NSMinX(visible), MIN(frame.origin.x, NSMaxX(visible) - NSWidth(frame)));
            frame.origin.y = MAX(NSMinY(visible), MIN(frame.origin.y, NSMaxY(visible) - NSHeight(frame)));
            [_window setFrame:frame display:NO];
        }
        [_window setFrameAutosaveName:key];
    }
}
- (void)updateToolbar {
    [self prepareWindow];
    // 复用同一个 NSToolbar 实例，按模式原地增删按钮；不再销毁重建 toolbar 或强制改写窗口 frame，
    // 彻底消除切换 Work / OPS / 展开右栏时窗口忽大忽小或跳动的问题。
    NSString *variant = [_state[@"work"] boolValue] ? ([_state[@"hasPanel"] boolValue]?@"work":@"start") : @"ops";
    NSToolbar *toolbar = _window.toolbar;
    if (toolbar && !toolbar.customizationPaletteIsRunning) {
        if (![_layoutID isEqual:variant]) {
            if (!_layouts) _layouts = [NSMutableDictionary dictionary];
            if (_layoutID) _layouts[_layoutID] = [toolbar.items valueForKey:@"itemIdentifier"];
            _layoutID = variant;
            NSArray *desired = _layouts[variant] ?: [self toolbarDefaultItemIdentifiers:toolbar];
            NSArray *current = [toolbar.items valueForKey:@"itemIdentifier"];
            if (![current isEqualToArray:desired]) {
                while (toolbar.items.count) [toolbar removeItemAtIndex:toolbar.items.count - 1];
                for (NSString *key in desired) {
                    [toolbar insertItemWithItemIdentifier:key atIndex:toolbar.items.count];
                }
            } else {
                for (NSToolbarItem *i in toolbar.items) [self configure:i];
            }
        } else {
            for (NSToolbarItem *i in toolbar.items) [self configure:i];
        }
    }
    if (!_appMenu && NSApp.mainMenu) {
        _appMenu = [NSMenu new];
        NSMenuItem *root = [[NSMenuItem alloc] initWithTitle:@"OPS" action:nil keyEquivalent:@""];
        _appMenu.title = @"OPS";
        root.submenu = _appMenu;
        [NSApp.mainMenu insertItem:root atIndex:MIN(2,NSApp.mainMenu.numberOfItems)];
    }
    _appMenu.autoenablesItems = NO;
    [_appMenu removeAllItems];
    NSArray *commands = @[
        @[@"settings",_zh?@"设置…":@"Settings…",@","],
        @[@"create",[_state[@"work"] boolValue]?(_zh?@"新建任务":@"New Task"):(_zh?@"新建终端标签":@"New Terminal Tab"),@"n"],
        @[@"closeTab",_zh?@"关闭当前标签":@"Close Tab",@"w"],
        @[@"back",_zh?@"后退":@"Back",@"["],
        @[@"forward",_zh?@"前进":@"Forward",@"]"]
    ];
    for (NSArray *row in commands) {
        NSMenuItem *cmd = [self item:row[0] label:row[1]];
        if ([_state[@"keys"] containsObject:row[2]]) cmd.keyEquivalent = row[2];
        [_appMenu addItem:cmd];
    }
    [_appMenu addItem:NSMenuItem.separatorItem];
    BOOL isWork = [_state[@"work"] boolValue];
    [_appMenu addItem:[self item:@"search" label:nil]];
    [_appMenu addItem:NSMenuItem.separatorItem];
    NSMenuItem *workItem = [self item:@"work" label:nil];
    workItem.state = isWork ? NSControlStateValueOn : NSControlStateValueOff;
    [_appMenu addItem:workItem];
    NSMenuItem *opsItem = [self item:@"ops" label:nil];
    opsItem.state = !isWork ? NSControlStateValueOn : NSControlStateValueOff;
    [_appMenu addItem:opsItem];
    [_appMenu addItem:NSMenuItem.separatorItem];
    for (NSString *key in @[@"new",@"chat",@"ssh",@"security",@"automations"]) {
        [_appMenu addItem:[self item:key label:nil]];
    }
    [_appMenu addItem:NSMenuItem.separatorItem];
    for (NSString *key in @[@"sidebar",@"share"]) {
        if ([key isEqual:@"sidebar"]) {
            if (![_state[@"hasSide"] boolValue]) continue;
            NSString *label = [_state[@"sidebar"] boolValue]
                ? [self text:@"Hide Sidebar" zh:@"收起侧栏"]
                : [self text:@"Show Sidebar" zh:@"展开侧栏"];
            [_appMenu addItem:[self item:key label:label]];
            continue;
        }
        [_appMenu addItem:[self item:key label:nil]];
    }
    [_appMenu addItem:NSMenuItem.separatorItem];
    NSMenuItem *themeRoot = [[NSMenuItem alloc] initWithTitle:self.labels[@"theme"] action:nil keyEquivalent:@""];
    themeRoot.image = [self icon:@"theme"];
    NSMenu *themeMenu = [[NSMenu alloc] initWithTitle:self.labels[@"theme"]];
    for (NSArray *pair in @[@[@"system",_zh?@"跟随系统":@"System"],@[@"light",_zh?@"浅色":@"Light"],@[@"dark",_zh?@"深色":@"Dark"]]) {
        NSMenuItem *ti = [self item:[NSString stringWithFormat:@"theme:%@",pair[0]] label:pair[1]];
        ti.state = [_state[@"theme"] isEqual:pair[0]] ? NSControlStateValueOn : NSControlStateValueOff;
        [themeMenu addItem:ti];
    }
    themeRoot.submenu = themeMenu;
    [_appMenu addItem:themeRoot];
    for (NSString *key in @[@"glass",@"pin",@"notify"]) {
        NSMenuItem *i = [self item:key label:nil];
        i.state = [_state[key] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
        [_appMenu addItem:i];
    }
    NSMenuItem *guard = [self item:@"protect" label:_zh?@"敏感操作验证身份":@"Verify Identity for Sensitive Actions"];
    guard.state = [NSUserDefaults.standardUserDefaults boolForKey:protectionKey];
    [_appMenu addItem:guard];
    NSMenuItem *shortcut = [self item:@"shortcut" label:_zh?@"全局搜索快捷键 ⌃⌥⌘K":@"Global Search Shortcut ⌃⌥⌘K"];
    shortcut.state = opsKey ? NSControlStateValueOn : NSControlStateValueOff;
    [_appMenu addItem:shortcut];
    NSMenuItem *print = [self item:@"print" label:_zh?@"打印选区或当前快照…":@"Print Selection or Current Snapshot…"];
    if ([_state[@"keys"] containsObject:@"p"]) print.keyEquivalent = @"p";
    [_appMenu addItem:print];

    if (NSApp.mainMenu) {
        if (!_help && !NSApp.helpMenu) {
            _help = [NSMenu new];
            NSMenuItem *root = [NSMenuItem new];
            root.submenu = _help;
            [NSApp.mainMenu addItem:root];
            NSApp.helpMenu = _help;
        }
        if (_help) {
            _help.title = _zh ? @"帮助" : @"Help";
            [_help removeAllItems];
            [_help addItem:[self item:@"help" label:_zh?@"Ops Workbench 项目主页":@"Ops Workbench on GitHub"]];
        }
        if (!_viewMenu) {
            _viewMenu = [NSMenu new];
            _viewMenu.title = _zh ? @"显示" : @"View";
            NSMenuItem *viewRoot = [[NSMenuItem alloc] initWithTitle:_viewMenu.title action:nil keyEquivalent:@""];
            viewRoot.submenu = _viewMenu;
            [NSApp.mainMenu insertItem:viewRoot atIndex:MIN(3, NSApp.mainMenu.numberOfItems)];
        }
        _viewMenu.title = _zh ? @"显示" : @"View";
        _viewMenu.autoenablesItems = NO;
        [_viewMenu removeAllItems];
        NSMenuItem *sbItem = [self item:@"sidebar" label:[_state[@"sidebar"] boolValue]
            ? [self text:@"Hide Sidebar" zh:@"收起侧栏"]
            : [self text:@"Show Sidebar" zh:@"展开侧栏"]];
        sbItem.keyEquivalent = @"s";
        sbItem.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagOption;
        sbItem.enabled = [_state[@"hasSide"] boolValue];
        [_viewMenu addItem:sbItem];
        NSMenuItem *panelItem = [self item:@"panel" label:[_state[@"panel"] boolValue]
            ? [self text:@"Hide Right Panel" zh:@"收起右侧面板"]
            : [self text:@"Show Right Panel" zh:@"展开右侧面板"]];
        panelItem.keyEquivalent = @"p";
        panelItem.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagOption;
        panelItem.enabled = [_state[@"hasPanel"] boolValue];
        [_viewMenu addItem:panelItem];
        [_viewMenu addItem:NSMenuItem.separatorItem];
        NSMenuItem *viewThemeRoot = [[NSMenuItem alloc] initWithTitle:self.labels[@"theme"] action:nil keyEquivalent:@""];
        viewThemeRoot.image = [self icon:@"theme"];
        NSMenu *viewThemeMenu = [[NSMenu alloc] initWithTitle:self.labels[@"theme"]];
        for (NSArray *pair in @[@[@"system",_zh?@"跟随系统":@"System"],@[@"light",_zh?@"浅色":@"Light"],@[@"dark",_zh?@"深色":@"Dark"]]) {
            NSMenuItem *ti = [self item:[NSString stringWithFormat:@"theme:%@",pair[0]] label:pair[1]];
            ti.state = [_state[@"theme"] isEqual:pair[0]] ? NSControlStateValueOn : NSControlStateValueOff;
            [viewThemeMenu addItem:ti];
        }
        viewThemeRoot.submenu = viewThemeMenu;
        [_viewMenu addItem:viewThemeRoot];
        for (NSString *key in @[@"glass",@"pin"]) {
            NSMenuItem *i = [self item:key label:nil];
            i.state = [_state[key] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
            [_viewMenu addItem:i];
        }
        [_viewMenu addItem:NSMenuItem.separatorItem];
        BOOL isFull = (_window.styleMask & NSWindowStyleMaskFullScreen) != 0;
        NSMenuItem *fsItem = [self item:@"fullscreen" label:isFull
            ? [self text:@"Exit Full Screen" zh:@"退出全屏幕"]
            : [self text:@"Enter Full Screen" zh:@"进入全屏幕"]];
        fsItem.keyEquivalent = @"f";
        fsItem.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagControl;
        [_viewMenu addItem:fsItem];
        [_viewMenu addItem:[self item:@"customize" label:_zh?@"自定义工具栏…":@"Customize Toolbar…"]];

        if (!_goMenu) {
            _goMenu = [NSMenu new];
            _goMenu.title = _zh ? @"前往" : @"Go";
            NSMenuItem *goRoot = [[NSMenuItem alloc] initWithTitle:_goMenu.title action:nil keyEquivalent:@""];
            goRoot.submenu = _goMenu;
            [NSApp.mainMenu insertItem:goRoot atIndex:MIN(4, NSApp.mainMenu.numberOfItems)];
        }
        _goMenu.title = _zh ? @"前往" : @"Go";
        _goMenu.autoenablesItems = NO;
        [_goMenu removeAllItems];
        NSMenuItem *goWork = [self item:@"work" label:nil];
        goWork.state = isWork ? NSControlStateValueOn : NSControlStateValueOff;
        [_goMenu addItem:goWork];
        NSMenuItem *goOps = [self item:@"ops" label:nil];
        goOps.state = !isWork ? NSControlStateValueOn : NSControlStateValueOff;
        [_goMenu addItem:goOps];
        [_goMenu addItem:NSMenuItem.separatorItem];
        NSArray *goRows = @[
            @[@"go:ssh", _zh?@"终端":@"Terminal", @"1"],
            @[@"go:services", _zh?@"服务":@"Services", @"2"],
            @[@"go:logs", _zh?@"日志":@"Logs", @"3"],
            @[@"go:database", _zh?@"数据库":@"Database", @"4"],
            @[@"go:projects", _zh?@"项目":@"Projects", @"5"]
        ];
        for (NSArray *row in goRows) {
            NSMenuItem *gi = [self item:row[0] label:row[1]];
            gi.keyEquivalent = row[2];
            gi.keyEquivalentModifierMask = NSEventModifierFlagCommand;
            [_goMenu addItem:gi];
        }
        [_goMenu addItem:NSMenuItem.separatorItem];
        for (NSString *key in @[@"new",@"chat",@"security",@"automations",@"search"]) {
            [_goMenu addItem:[self item:key label:nil]];
        }
    }

}
- (void)refreshAppearance {
    BOOL glass = [_state[@"glass"] boolValue] && !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceTransparency;
    if (@available(macOS 12,*)) {
        for (NSView *v in _window.contentView.subviews) {
            if ([v isKindOfClass:WKWebView.class]) ((WKWebView *)v).underPageBackgroundColor = glass ? NSColor.clearColor : NSColor.windowBackgroundColor;
        }
    }
    _window.appearance = [_state[@"theme"] isEqual:@"system"] ? nil :
        [NSAppearance appearanceNamed:[_state[@"theme"] isEqual:@"dark"] ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    _preferences.window.appearance = _window.appearance;
    if (_glass != glass) {
        _glass = glass;
        for (NSView *v in _surfaces.allValues) [v removeFromSuperview];
        [_surfaces removeAllObjects];
        [self layoutSurfaces:_frames];
        if (_panel.visible) [self closeSearch];
    }
    NSColor *accent = [NSColor.controlAccentColor colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    emitOps([NSString stringWithFormat:@"appearance:%d:%d:%.0f %.0f %.0f",_glass,
          NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion,accent.redComponent*255,accent.greenComponent*255,accent.blueComponent*255]);
}
- (void)layoutSurfaces:(NSDictionary *)frames {
    _frames = frames;
    NSView *parent = _window.contentView;
    if (!parent || !_glass) return;
    for (NSString *key in _surfaces.allKeys) {
        if (!frames[key]) { [_surfaces[key] removeFromSuperview]; [_surfaces removeObjectForKey:key]; }
    }
    for (NSString *key in frames) {
        NSArray *box = frames[key];
        if (box.count != 4) continue;
        CGFloat y = [box[1] doubleValue], h = [box[3] doubleValue];
        NSRect rect = NSMakeRect([box[0] doubleValue], parent.flipped ? y : NSHeight(parent.bounds)-y-h, [box[2] doubleValue], h);
        if (NSIsEmptyRect(rect)) continue;
        NSView *v = _surfaces[key];
        if (!v) {
            NSView *base = [[NSView alloc] initWithFrame:NSMakeRect(0,0,rect.size.width,h)];
            base.autoresizingMask = NSViewWidthSizable|NSViewHeightSizable;
            v = material(base,[key isEqual:@"composer"] ? 20 : 12, YES);
            _surfaces[key] = v;
            [parent addSubview:v positioned:NSWindowBelow relativeTo:nil];
        }
        if (!NSEqualRects(v.frame,rect)) {
            [CATransaction begin];
            [CATransaction setDisableActions:YES];
            v.frame = rect;
            [CATransaction commit];
        }
    }
}
#include "Assistant.h"
#include "Desktop.h"
#include "Palette.h"
- (void)closePreview {
    [_quick close];
    _quick = nil;
    _preview.delegate = nil;
    [_preview close];
    _preview = nil;
    if (_cache) [NSFileManager.defaultManager removeItemAtURL:_cache error:nil];
    _cache = nil;
}
- (void)windowWillClose:(NSNotification *)note {
    if (note.object == _preview) { _preview = nil; [self closePreview]; }
}
- (BOOL)previewData:(NSDictionary *)data {
    NSString *ext = [data[@"ext"] lowercaseString];
    if (![@[@"png",@"jpg",@"jpeg",@"gif",@"webp",@"pdf",@"txt",@"md",@"csv",@"log"] containsObject:ext]) return NO;
    NSData *bytes = [[NSData alloc] initWithBase64EncodedString:data[@"bytes"] options:0];
    if (!bytes || bytes.length > 8388608) return NO;
    [self closePreview];
    NSURL *dir = [NSURL fileURLWithPath:[NSTemporaryDirectory() stringByAppendingPathComponent:[@"ops-preview-" stringByAppendingString:NSUUID.UUID.UUIDString]] isDirectory:YES];
    if (![NSFileManager.defaultManager createDirectoryAtURL:dir withIntermediateDirectories:NO attributes:@{NSFilePosixPermissions:@0700} error:nil]) return NO;
    _cache = dir;
    NSURL *file = [dir URLByAppendingPathComponent:[@"Preview." stringByAppendingString:ext]];
    if (![bytes writeToURL:file options:NSDataWritingWithoutOverwriting error:nil]) { [self closePreview]; return NO; }
    _preview = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,720,510) styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskResizable backing:NSBackingStoreBuffered defer:NO];
    _preview.releasedWhenClosed = NO;
    _preview.delegate = self;
    _preview.title = data[@"name"];
    _quick = [[QLPreviewView alloc] initWithFrame:_preview.contentView.bounds style:QLPreviewViewStyleNormal];
    if (!_quick) { [self closePreview]; return NO; }
    _preview.contentView = _quick;
    _quick.previewItem = file;
    [_preview setFrameTopLeftPoint:NSMakePoint(NSMidX(_window.frame)-360,NSMidY(_window.frame)+255)];
    [_preview makeKeyAndOrderFront:nil];
    return YES;
}
#include "ContextMenu.h"
#include "Banners.h"
- (void)showAlert:(NSDictionary *)d {
    if (!_window) {
        emitOps([NSString stringWithFormat:@"alert:%@:cancel", d[@"token"] ?: @""]);
        return;
    }
    NSString *token = [d[@"token"] isKindOfClass:NSString.class] ? d[@"token"] : @"";
    NSAlert *alert = [NSAlert new];
    alert.messageText = [d[@"title"] isKindOfClass:NSString.class] ? d[@"title"] : @"";
    alert.informativeText = [d[@"description"] isKindOfClass:NSString.class] ? d[@"description"] : @"";
    NSString *phrase = [d[@"phrase"] isKindOfClass:NSString.class] ? d[@"phrase"] : nil;
    BOOL danger = [d[@"danger"] boolValue] || phrase.length > 0;
    alert.alertStyle = danger ? NSAlertStyleCritical : NSAlertStyleInformational;
    NSString *confirmTitle = [d[@"confirm"] isKindOfClass:NSString.class] && [d[@"confirm"] length]
        ? d[@"confirm"] : (_zh ? @"确定" : @"Confirm");
    NSString *cancelTitle = [d[@"cancel"] isKindOfClass:NSString.class] && [d[@"cancel"] length]
        ? d[@"cancel"] : (_zh ? @"取消" : @"Cancel");
    NSButton *confirmBtn = [alert addButtonWithTitle:confirmTitle];
    NSButton *cancelBtn = [alert addButtonWithTitle:cancelTitle];
    alert.window.identifier = token;
    OpsPhraseField *field = nil;
    if (phrase.length) {
        NSString *hint = d[@"phraseLabel"] ?: phrase;
        alert.informativeText = [NSString stringWithFormat:@"%@\n\n%@",alert.informativeText,hint];
        field = [[OpsPhraseField alloc] initWithFrame:NSMakeRect(0,0,340,26)];
        field.phrase = phrase;
        field.placeholderString = phrase;
        [field setAccessibilityLabel:hint];
        field.cell.usesSingleLineMode = YES;
        field.confirm = confirmBtn;
        field.delegate = field;
        confirmBtn.enabled = NO;
        alert.window.initialFirstResponder = field;
    }
    NSArray *rows = d[@"summaryRows"];
    if (!field && [rows isKindOfClass:NSArray.class] && rows.count) {
        alert.accessoryView = opsSummaryView(rows, _window);
    } else {
        NSString *detail = alert.informativeText;
        alert.informativeText = @"";
        opsAlertText(alert, detail, field);
    }
    if (danger) {
        if (@available(macOS 11, *)) {
            confirmBtn.hasDestructiveAction = YES;
        }
        // 危险删除确认框：默认回车落在「取消」，防止误按回车直接删除。
        confirmBtn.keyEquivalent = @"";
        cancelBtn.keyEquivalent = @"\r";
    }
    [alert beginSheetModalForWindow:_window completionHandler:^(NSModalResponse response) {
        NSString *res = @"cancel";
        if (response == NSAlertFirstButtonReturn && (!field || field.matches))
            res = field ? [@"ok:" stringByAppendingString:field.phrase] : @"ok";
        emitOps([NSString stringWithFormat:@"alert:%@:%@", token, res]);
    }];
}
- (void)showUpdateAlert:(NSDictionary *)d {
    if (!_window) {
        emitOps([NSString stringWithFormat:@"alert:%@:later", d[@"token"] ?: @""]);
        return;
    }
    NSString *token = [d[@"token"] isKindOfClass:NSString.class] ? d[@"token"] : @"";
    NSAlert *alert = [NSAlert new];
    alert.alertStyle = NSAlertStyleInformational;
    alert.messageText = [d[@"title"] isKindOfClass:NSString.class] ? d[@"title"] : @"";
    alert.informativeText = [d[@"description"] isKindOfClass:NSString.class] ? d[@"description"] : @"";
    NSString *installTitle = [d[@"install"] isKindOfClass:NSString.class] && [d[@"install"] length]
        ? d[@"install"] : (_zh ? @"立即下载安装" : @"Download and install");
    NSString *laterTitle = [d[@"later"] isKindOfClass:NSString.class] && [d[@"later"] length]
        ? d[@"later"] : (_zh ? @"稍后提醒" : @"Remind me later");
    NSString *notesTitle = [d[@"notes"] isKindOfClass:NSString.class] && [d[@"notes"] length]
        ? d[@"notes"] : (_zh ? @"查看更新日志" : @"Release notes");
    [alert addButtonWithTitle:installTitle];
    NSButton *laterBtn = [alert addButtonWithTitle:laterTitle];
    [alert addButtonWithTitle:notesTitle];
    laterBtn.keyEquivalent = @"\033";
    [alert beginSheetModalForWindow:_window completionHandler:^(NSModalResponse response) {
        NSString *res = response == NSAlertFirstButtonReturn ? @"install"
            : response == NSAlertThirdButtonReturn ? @"notes" : @"later";
        emitOps([NSString stringWithFormat:@"alert:%@:%@", token, res]);
    }];
}
- (BOOL)update:(NSDictionary *)d {
    NSString *kind = d[@"kind"];
    OpsShell *dialog = opsDialogControls(_window);
    if (dialog && [@[@"context",@"picker",@"nameInput",@"dateInput",@"creation",@"alert",
                      @"cancelSheet",@"messageSheet",@"updateAlert",@"toast",@"preview",@"attachmentImage"] containsObject:kind]) {
        return [dialog update:d];
    }
    if ([kind isEqual:@"creation"]) return [[OpsCreationSheet new] present:d parent:_window];
    if ([kind isEqual:@"cancelSheet"]) {
        NSWindow *sheet = _window.attachedSheet;
        if (sheet && [sheet.identifier isEqual:d[@"token"]]) [_window endSheet:sheet returnCode:NSModalResponseCancel];
        return YES;
    }
    if ([kind isEqual:@"preferences"]) {
        if (_window.attachedSheet) return NO;
        if (!_preferences) _preferences = [OpsPreferences new];
        _preferences.window.appearance = _window.appearance;
        _preferences.snapshot = _state;
        [_preferences display:_preferences.category];
        [_preferences showWindow:nil];
        return YES;
    }
    if ([kind isEqual:@"tools"]) {
        if (!_preferences) _preferences = [OpsPreferences new];
        _preferences.tools = d;
        if (_preferences.window.visible && [_preferences.category isEqual:@"mcp"]) [_preferences display:@"mcp"];
        return YES;
    }
    if ([kind isEqual:@"terminalFont"]) { [self openFonts]; return YES; }
    if ([kind isEqual:@"terminalColor"]) { [self openColors]; return YES; }
    if ([kind isEqual:@"print"]) return [self printSnapshot:d];
    if ([kind isEqual:@"findStart"]) {
        if (_window.attachedSheet || _panel || ![d[@"token"] length]) return NO;
        [_find closeFind];
        _find = [OpsFindBar new];
        [_find open:_window data:d chinese:_zh];
        return YES;
    }
    if ([kind isEqual:@"findCount"]) { [_find result:d]; return YES; }
    if ([kind isEqual:@"findEnd"] && [_find.token isEqual:d[@"token"]]) { [_find closeFind]; return YES; }
    if ([kind isEqual:@"picker"]) {
        [_picker close];
        _picker = opsPresentPicker(_window,d);
        return _picker != nil;
    }
    if ([kind isEqual:@"state"]) {
        _state = d;
        if (_preferences.window.visible) {
            _preferences.snapshot = d;
            [_preferences display:_preferences.category];
        }
        _window.documentEdited = [d[@"edited"] boolValue];
        _zh = [d[@"language"] hasPrefix:@"zh"];
        [self updateToolbar];
        [self refreshAppearance];
        _ready = YES;
    } else if ([kind isEqual:@"selection"]) {
        [_selection dismiss];
        _selection = [OpsSelectionMenu showFor:_window data:d];
        return _selection != nil;
    } else if ([kind isEqual:@"hideSelection"]) {
        if ([_selection.token isEqual:d[@"token"]]) {
            [_selection dismiss];
            _selection = nil;
        }
    } else if ([kind isEqual:@"showMain"]) emitOps(@"show");
    else if ([kind isEqual:@"caption"]) {
        NSString *title = d[@"title"];
        _window.titleVisibility = NSWindowTitleHidden; // Keep Work / OPS next to traffic lights.
        _window.title = title.length ? title : @"Ops Workbench";
        if (@available(macOS 11,*)) _window.subtitle = d[@"subtitle"] ?: @"";
    } else if ([kind isEqual:@"drag"]) return beginPromise(_window,d);
    else if ([kind isEqual:@"dropResult"]) [promises[d[@"token"]] finish:[d[@"ok"] boolValue]];
    else if ([kind isEqual:@"segments"]) return [self syncSegments:d];
    else if ([kind isEqual:@"rail"]) {
        NSView *parent = _window.contentView;
        if (!_rail) {
            _rail = [[OpsRail alloc] initWithFrame:parent.bounds];
            _rail.autoresizingMask = NSViewHeightSizable | NSViewWidthSizable;
            [parent addSubview:_rail positioned:NSWindowAbove relativeTo:nil];
        }
        return [_rail render:d[@"items"] glass:_glass];
    } else if ([kind isEqual:@"frames"]) {
        [self layoutSurfaces:d[@"frames"]];
    } else if ([kind isEqual:@"search"]) {
        if (!_ready || _window.attachedSheet || ![d[@"token"] length]) return NO;
        [self openSearch:d];
    } else if ([kind isEqual:@"dismiss"]) {
        if ([_searchToken isEqual:d[@"token"]]) [self closeSearch];
    } else if ([kind isEqual:@"results"]) {
        if (_panel && [_searchToken isEqual:d[@"token"]] && _revision == [d[@"revision"] unsignedIntegerValue]
            && [_field.stringValue isEqual:d[@"query"]]) {
            _waiting = NO;
            _catalog = d[@"rows"];
            [self filter];
            if (_pendingEnter) { _pendingEnter = NO; [self choose]; }
        }
    } else if ([kind isEqual:@"monitor"]) {
        _monitor = d;
        if (_assistant.shown) [self refreshAssistant];
        NSApp.dockTile.badgeLabel = d[@"badge"];
    } else if ([kind isEqual:@"transferProgress"]) {
        double value = [d[@"progress"] doubleValue];
        if (value>=0 && !_progress) {
            _progress = [[NSProgressIndicator alloc] initWithFrame:NSMakeRect(0,0,90,12)];
            _progress.indeterminate = NO;
            _progress.controlSize = NSControlSizeSmall;
            _progress.maxValue = 1;
            _progress.displayedWhenStopped = YES;
            NSTitlebarAccessoryViewController *vc = [NSTitlebarAccessoryViewController new];
            vc.layoutAttribute = NSLayoutAttributeRight;
            vc.view = _progress;
            [_window addTitlebarAccessoryViewController:vc];
        }
        if (value<0 && _progress) {
            for (NSTitlebarAccessoryViewController *vc in [_window.titlebarAccessoryViewControllers copy])
                if (vc.view == _progress) [vc removeFromParentViewController];
            [_progress stopAnimation:nil];
            _progress = nil;
        }
        if (_progress) {
            BOOL unknown = [d[@"unknown"] boolValue];
            BOOL animate = unknown && !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
            _progress.indeterminate = unknown;
            if (animate) [_progress startAnimation:nil];
            else [_progress stopAnimation:nil];
            if (!unknown) _progress.doubleValue = value;
            _progress.toolTip = d[@"label"];
            [_progress setAccessibilityLabel:d[@"label"]];
        }
    } else if ([kind isEqual:@"context"]) {
        NSView *view = _window.contentView;
        CGFloat y = [d[@"y"] doubleValue];
        NSPoint point = NSMakePoint([d[@"x"] doubleValue],view.flipped ? y : NSHeight(view.bounds)-y);
        NSMenu *menu = [self popupItems:d[@"rows"]];
        NSString *token = d[@"token"];
        if (!view || !token.length || !menu.numberOfItems) return NO;
        dispatch_async(dispatch_get_main_queue(), ^{
            // Successful tracking delivers act: itself. Never race that event
            // with a second cleanup event, even for a nested submenu.
            BOOL selected = NO;
            @try {
                if (view.window && !view.window.attachedSheet)
                    selected = [menu popUpMenuPositioningItem:nil atLocation:point inView:view];
            } @catch (NSException *error) {
                NSLog(@"OPS menu: %@",error.name);
            }
            if (!selected) emitOps([@"contextEnd:" stringByAppendingString:token]);
        });
    } else if ([kind isEqual:@"files"]) {
        NSArray *files = [NSPasteboard.generalPasteboard readObjectsForClasses:@[NSURL.class] options:@{NSPasteboardURLReadingFileURLsOnlyKey:@YES}];
        if (!files.count) return NO;
        NSMutableArray *paths = [NSMutableArray array];
        for (NSURL *url in files) if (url.fileURL && url.path) [paths addObject:url.path];
        NSData *json = [NSJSONSerialization dataWithJSONObject:paths options:0 error:nil];
        emitOps([NSString stringWithFormat:@"files:%@:%@",d[@"token"],[[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding]]);
    } else if ([kind isEqual:@"preview"]) return [self previewData:d];
    else if ([kind isEqual:@"info"]) {
        NSAlert *a = [NSAlert new];
        a.messageText = d[@"name"];
        a.informativeText = d[@"detail"];
        a.icon = [NSWorkspace.sharedWorkspace iconForFileType:[d[@"name"] pathExtension]];
        [a beginSheetModalForWindow:_window completionHandler:nil];
    } else if ([kind isEqual:@"share"]) {
        if (![d[@"text"] length]) return NO;
        NSSharingServicePicker *picker = [[NSSharingServicePicker alloc] initWithItems:@[d[@"text"]]];
        [picker showRelativeToRect:NSMakeRect(NSMidX(_window.contentView.bounds),NSMidY(_window.contentView.bounds),1,1) ofView:_window.contentView preferredEdge:NSRectEdgeMaxY];
    } else if ([kind isEqual:@"toast"]) return [self showToast:d];
    else if ([kind isEqual:@"alert"]) [self showAlert:d];
    else if ([kind isEqual:@"updateAlert"]) [self showUpdateAlert:d];
    else if ([kind isEqual:@"attention"]) [NSApp requestUserAttention:NSInformationalRequest];
    else if ([kind isEqual:@"edited"]) { if (_window) _window.documentEdited = [d[@"edited"] boolValue]; }
    else if ([kind isEqual:@"typeIcons"]) return opsIcons(d);
    else if ([kind isEqual:@"nameInput"] || [kind isEqual:@"dateInput"]) return opsInput(_window,d);
    else return systemAction(d,_zh);
    return YES;
}
- (void)appearanceChanged:(NSNotification *)note { if (_ready) [self refreshAppearance]; }
- (void)terminate:(NSNotification *)note {
    [_selection dismiss];
    opsStopShortcut();
    [_picker close];
    [_assistant close];
    [_find closeFind];
    [_preferences close];
    if (NSApp.servicesProvider == self) NSApp.servicesProvider = nil;
    [self closePreview];
    [self closeBanner];
    [self removeAllSegmentControls];
    [notifications remove:nil];
    for (OpsPromise *p in promises.allValues) [p finish:NO];
    if (dragMonitor) [NSEvent removeMonitor:dragMonitor];
    dragMonitor = nil;
    dragEvent = nil;
}
@end

bool ops_install(void *handle, Action callback) {
    if (!NSThread.isMainThread || !handle) return false;
    sendAction = callback;
    shell = [OpsShell new];
    shell.window = (__bridge NSWindow *)handle;
    if (!opsRegisterDock(NSApp.delegate)) NSLog(@"OPS: Dock menu delegate unavailable");
    __block CGFloat travelX = 0, travelY = 0;
    __block NSTimeInterval lastSwipe = -1;
    dragMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDragged | NSEventMaskLeftMouseUp | NSEventMaskSwipe | NSEventMaskScrollWheel handler:^NSEvent *(NSEvent *e){
        if (e.window == shell.window) {
            CGFloat direction = e.type == NSEventTypeSwipe ? e.deltaX : 0;
            if (e.type == NSEventTypeScrollWheel && e.hasPreciseScrollingDeltas && !e.momentumPhase) {
                if (e.phase & NSEventPhaseBegan) travelX = travelY = 0;
                if (e.phase & (NSEventPhaseChanged | NSEventPhaseBegan)) {
                    travelX += e.scrollingDeltaX;
                    travelY += fabs(e.scrollingDeltaY);
                }
                if (e.phase & NSEventPhaseEnded && fabs(travelX) > 92 && fabs(travelX) > 3*travelY)
                    direction = travelX;
            }
            if (direction && !shell.window.attachedSheet && e.timestamp-lastSwipe > 0.4) {
                lastSwipe = e.timestamp;
                NSPoint pt = [shell.window.contentView convertPoint:e.locationInWindow fromView:nil];
                emitOps([NSString stringWithFormat:@"swipe:%d:%.0f:%.0f",direction>0?-1:1,pt.x,
                    shell.window.contentView.flipped?pt.y:NSHeight(shell.window.contentView.bounds)-pt.y]);
            }
            if (e.type == NSEventTypeLeftMouseDragged) dragEvent = e;
            if (e.type == NSEventTypeLeftMouseUp) dragEvent = nil;
        }
        return e;
    }];
    shell.zh = [NSLocale.preferredLanguages.firstObject hasPrefix:@"zh"];
    shell.recent = [NSMutableArray array];
    shell.surfaces = [NSMutableDictionary dictionary];
    shell.segmentControls = [NSMutableDictionary dictionary];
    shell.segmentHosts = [NSMutableDictionary dictionary];
    shell.status = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    shell.status.button.image = [shell icon:@"monitor"];
    if (!shell.status.button.image) shell.status.button.title = @"OPS";
    shell.status.button.toolTip = @"Ops Workbench";
    shell.status.button.target = shell;
    shell.status.button.action = @selector(toggleAssistant:);
    if (!NSApp.servicesProvider) NSApp.servicesProvider = shell;
    if ([NSUserDefaults.standardUserDefaults boolForKey:@"OpsGlobalPalette"]) opsStartShortcut();
    [shell prepareWindow];
    [NSWorkspace.sharedWorkspace.notificationCenter addObserver:shell selector:@selector(appearanceChanged:) name:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification object:nil];
    [NSNotificationCenter.defaultCenter addObserver:shell selector:@selector(appearanceChanged:) name:NSSystemColorsDidChangeNotification object:nil];
    [NSNotificationCenter.defaultCenter addObserver:shell selector:@selector(terminate:) name:NSApplicationWillTerminateNotification object:nil];
    return true;
}
bool ops_update(const char *payload) {
    if (!NSThread.isMainThread || !shell) return false;
    @autoreleasepool {
        @try {
            NSData *json = [NSData dataWithBytesNoCopy:(void *)payload length:strlen(payload) freeWhenDone:NO];
            NSDictionary *value = [NSJSONSerialization JSONObjectWithData:json options:0 error:nil];
            return [value isKindOfClass:NSDictionary.class] && [shell update:value];
        } @catch (NSException *e) {
            NSLog(@"OPS native UI: %@",e.name);
            return false;
        }
    }
}
