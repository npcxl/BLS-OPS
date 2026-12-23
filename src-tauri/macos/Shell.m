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
static NSImage *roundedMask(CGFloat radius) {
    CGFloat edge = radius * 2 + 2;
    NSImage *image = [NSImage imageWithSize:NSMakeSize(edge, edge) flipped:NO drawingHandler:^BOOL(NSRect rect) {
        [NSColor.blackColor setFill];
        [[NSBezierPath bezierPathWithRoundedRect:rect xRadius:radius yRadius:radius] fill];
        return YES;
    }];
    image.capInsets = NSEdgeInsetsMake(radius, radius, radius, radius);
    image.resizingMode = NSImageResizingModeStretch;
    return image;
}
static NSView *material(NSView *content, CGFloat radius, BOOL transparent) {
    NSView *v = content;
    if (transparent && !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceTransparency) {
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
        if (@available(macOS 26, *)) {
            content.wantsLayer = YES;
            content.layer.cornerRadius = radius;
            content.layer.masksToBounds = YES;
            NSGlassEffectView *g = [[NSGlassEffectView alloc] initWithFrame:content.frame];
            g.cornerRadius = radius;
            g.wantsLayer = YES;
            g.layer.cornerRadius = radius;
            g.layer.masksToBounds = YES;
            g.layer.backgroundColor = NSColor.clearColor.CGColor;
            g.contentView = content;
            return g;
        }
#endif
        NSVisualEffectView *effect = [[NSVisualEffectView alloc] initWithFrame:content.frame];
        effect.material = radius >= 14 ? NSVisualEffectMaterialPopover : NSVisualEffectMaterialSidebar;
        effect.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        effect.state = NSVisualEffectStateFollowsWindowActiveState;
        if (radius > 0) effect.maskImage = roundedMask(radius);
        [effect addSubview:content];
        v = effect;
    } else {
        content.wantsLayer = YES;
        content.layer.backgroundColor = NSColor.windowBackgroundColor.CGColor;
    }
    v.wantsLayer = YES;
    v.layer.cornerRadius = radius;
    v.layer.masksToBounds = YES;
    return v;
}

#import "Rail.h"
#import "System.h"
#import "Promise.h"
#import "Search.h"
#import "Selection.h"
#import "Inputs.h"

@interface OpsPanel : NSPanel
@end
@implementation OpsPanel
- (BOOL)canBecomeKeyWindow { return YES; }
@end
@interface OpsShell : NSObject <NSToolbarDelegate,NSSearchFieldDelegate,NSTableViewDataSource,NSTableViewDelegate,NSWindowDelegate,NSMenuDelegate>
@property(weak) NSWindow *window;
@property(strong) OpsRail *rail;
@property(strong) OpsSelectionMenu *selection;
@property(strong) NSStatusItem *status;
@property(copy) NSDictionary *state, *monitor;
@property(strong) NSPanel *panel, *preview, *banner;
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
@property BOOL glass;

@property(strong) NSProgressIndicator *progress;

- (void)prepareWindow;
- (void)updateToolbar;
- (void)refreshAppearance;
- (void)closeSearch;
- (void)closePreview;
@end
static OpsShell *shell;

@implementation OpsShell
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
        NSSegmentedControl *control = (id)item.view;
        if (!control) {
            control = [NSSegmentedControl segmentedControlWithLabels:@[@"Work",@"OPS"] trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(act:)];
            control.identifier = key;
            control.segmentStyle = NSSegmentStyleTexturedRounded;
            control.controlSize = NSControlSizeSmall;
            control.font = [NSFont systemFontOfSize:11 weight:NSFontWeightMedium];
            [control sizeToFit];
            item.view = control;
        }
        control.selectedSegment = [_state[@"work"] boolValue] ? 0 : 1;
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
        button.bezelStyle = NSBezelStyleTexturedRounded;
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
    _window.titleVisibility = NSWindowTitleHidden;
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
            _layoutID = variant;
            NSArray *desired = [self toolbarDefaultItemIdentifiers:toolbar];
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

    if (NSApp.mainMenu) {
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
- (void)menuNeedsUpdate:(NSMenu *)menu {
    if (menu != _status.menu) return;
    [menu removeAllItems];
    NSArray *rows = _monitor[@"rows"];
    if (_paused || !rows.count || [NSDate date].timeIntervalSince1970 - [_monitor[@"time"] doubleValue] > 30)
        rows = @[_paused ? (_zh ? @"菜单栏更新已暂停":@"Menu updates paused") : (_zh ? @"暂无数据或数据已过期":@"No data or stale")];
    for (NSString *line in rows) {
        NSMenuItem *row = [menu addItemWithTitle:line action:nil keyEquivalent:@""];
        row.enabled = NO;
    }
    [menu addItem:NSMenuItem.separatorItem];
    for (NSString *key in @[@"show",@"chat",@"ssh",@"monitor",@"security",@"automations",@"pause",@"quit"])
        [menu addItem:[self item:key label:nil]];
}
- (void)openSearch:(NSDictionary *)data {
    if (_panel && [_searchToken isEqual:data[@"token"]]) { [_panel makeKeyAndOrderFront:nil]; return; }
    if (_panel) [self closeSearch];
    _searchToken = data[@"token"];
    _revision = 0;
    _waiting = _pendingEnter = NO;
    _catalog = data[@"rows"];
    _previous = _window.firstResponder;
    NSRect screen = (_window.screen ?: NSScreen.mainScreen).visibleFrame;
    CGFloat w = MIN(670,NSWidth(screen)-36), h = MIN(448,NSHeight(screen)-60);
    NSRect frame = NSMakeRect(NSMidX(_window.frame)-w/2, NSMidY(_window.frame)-h/2+58,w,h);
    frame.origin.x = MIN(MAX(frame.origin.x,NSMinX(screen)),NSMaxX(screen)-w);
    frame.origin.y = MIN(MAX(frame.origin.y,NSMinY(screen)),NSMaxY(screen)-h);
    _panel = [[OpsPanel alloc] initWithContentRect:frame styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
    _panel.delegate = self;
    _panel.releasedWhenClosed = NO;
    _panel.opaque = NO;
    _panel.backgroundColor = NSColor.clearColor;
    // macOS 26 NSGlassEffectView 自带圆角玻璃描边与投影；再开窗口级 hasShadow 会在圆角外画出方形灰框。
    _panel.hasShadow = !hasNativeGlass(_glass);
    _panel.appearance = _window.appearance;
    _panel.animationBehavior = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion ? NSWindowAnimationBehaviorNone : NSWindowAnimationBehaviorUtilityWindow;
    NSView *content = [[NSView alloc] initWithFrame:NSMakeRect(0,0,w,h)];
    _field = [[NSSearchField alloc] initWithFrame:NSMakeRect(14,0,w-28,34)];
    if (@available(macOS 11,*)) _field.controlSize = NSControlSizeLarge;
    _field.font = [NSFont systemFontOfSize:16];
    _field.focusRingType = NSFocusRingTypeNone;
    _field.placeholderString = _zh ? @"搜索服务器、任务、文件与操作" : @"Search servers, tasks, files and actions";
    _field.delegate = self;
    // Preserve the native search cell's icon, cancel button and text insets.
    CGFloat fieldHeight = ceil(_field.intrinsicContentSize.height);
    _field.frame = NSMakeRect(14,h-floor((64+fieldHeight)/2),w-28,fieldHeight);
    [content addSubview:_field];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(10,44,w-20,h-108)];
    scroll.drawsBackground = NO;
    scroll.hasVerticalScroller = YES;
    scroll.autohidesScrollers = YES;
    _table = [[OpsSearchTable alloc] initWithFrame:scroll.contentView.bounds];
    if (@available(macOS 11,*)) _table.style = NSTableViewStyleFullWidth;
    _table.headerView = nil;
    _table.backgroundColor = NSColor.clearColor;
    _table.intercellSpacing = NSZeroSize;
    _table.rowHeight = 38;
    _table.columnAutoresizingStyle = NSTableViewFirstColumnOnlyAutoresizingStyle;
    _table.selectionHighlightStyle = NSTableViewSelectionHighlightStyleRegular;
    _table.delegate = self;
    _table.dataSource = self;
    _table.target = self;
    _table.doubleAction = @selector(openRow:);
    CGFloat categoryWidth = MIN(150, floor(w*0.26));
    for (NSString *key in @[@"title",@"category"]) {
        BOOL title = [key isEqual:@"title"];
        NSTableColumn *col = [[NSTableColumn alloc] initWithIdentifier:key];
        col.resizingMask = title ? NSTableColumnAutoresizingMask : NSTableColumnNoResizing;
        col.width = title ? scroll.contentSize.width-categoryWidth : categoryWidth;
        [_table addTableColumn:col];
    }
    scroll.documentView = _table;
    [_table sizeLastColumnToFit];
    [content addSubview:scroll];
    _emptyLabel = [NSTextField labelWithString:_zh ? @"没有匹配的结果" : @"No matching results"];
    _emptyLabel.textColor = NSColor.secondaryLabelColor;
    _emptyLabel.alignment = NSTextAlignmentCenter;
    _emptyLabel.frame = NSMakeRect(16,NSMidY(scroll.frame)-10,w-32,20);
    [content addSubview:_emptyLabel];
    NSBox *rule = [[NSBox alloc] initWithFrame:NSMakeRect(18,38,w-36,1)];
    rule.boxType = NSBoxSeparator;
    [content addSubview:rule];
    _countLabel = [NSTextField labelWithString:@""];
    NSTextField *hint = [NSTextField labelWithString:_zh ? @"↑ ↓  选择      ↩  打开      Esc  关闭" : @"↑ ↓  Select      ↩  Open      Esc  Dismiss"];
    for (NSTextField *label in @[_countLabel,hint]) {
        label.font = [NSFont systemFontOfSize:12];
        label.textColor = NSColor.secondaryLabelColor;
        [content addSubview:label];
    }
    _countLabel.frame = NSMakeRect(22,11,145,17);
    hint.alignment = NSTextAlignmentRight;
    hint.frame = NSMakeRect(164,11,w-186,17);
    _panel.contentView = material(content,20,_glass);
    [_panel invalidateShadow];
    [_window addChildWindow:_panel ordered:NSWindowAbove];
    [_panel makeKeyAndOrderFront:nil];
    [_panel makeFirstResponder:_field];
    [self filter];
}
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table { return _results.count; }
- (NSTableRowView *)tableView:(NSTableView *)table rowViewForRow:(NSInteger)row {
    OpsSearchRow *view = [table makeViewWithIdentifier:@"result" owner:self];
    if (!view) { view = [OpsSearchRow new]; view.identifier = @"result"; }
    return view;
}
- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    OpsSearchCell *cell = [table makeViewWithIdentifier:column.identifier owner:self];
    if (!cell) {
        cell = [OpsSearchCell new];
        cell.identifier = column.identifier;
        cell.category = [column.identifier isEqual:@"category"];
        NSTextField *text = [NSTextField labelWithString:@""];
        text.lineBreakMode = NSLineBreakByTruncatingTail;
        text.maximumNumberOfLines = 1;
        text.alignment = cell.category ? NSTextAlignmentRight : NSTextAlignmentLeft;
        text.textColor = cell.category ? NSColor.secondaryLabelColor : NSColor.labelColor;
        text.font = [NSFont systemFontOfSize:cell.category ? 12 : 14];
        [cell addSubview:text];
        cell.textField = text;
        if (!cell.category) {
            NSImageView *icon = [NSImageView new];
            icon.contentTintColor = NSColor.secondaryLabelColor;
            [cell addSubview:icon];
            cell.imageView = icon;
        }
    }
    NSDictionary *data = _results[row];
    cell.textField.stringValue = data[column.identifier] ?: @"";
    cell.toolTip = cell.textField.stringValue;
    if (!cell.category) cell.imageView.image = symbol(resultIcon(data[@"id"]),nil) ?: symbol(@"doc",nil);
    cell.needsLayout = YES;
    return cell;
}
- (void)filter {
    NSString *query = [_field.stringValue.lowercaseString stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
    NSMutableArray *top = [NSMutableArray array], *rest = [NSMutableArray array];
    for (NSDictionary *row in _catalog) {
        NSString *text = row[@"match"];
        if ([row[@"matched"] boolValue] || !query.length || [text containsString:query]) {
            if ([_recent containsObject:row[@"id"]] || (query.length && [text hasPrefix:query])) [top addObject:row];
            else [rest addObject:row];
        } else {
            NSUInteger i=0;
            for (NSUInteger j=0;j<text.length && i<query.length;j++)
                if ([text characterAtIndex:j]==[query characterAtIndex:i]) i++;
            if (i==query.length) [rest addObject:row];
        }
    }
    [top sortWithOptions:NSSortStable usingComparator:^NSComparisonResult(NSDictionary *a, NSDictionary *b) {
        NSUInteger x = [self.recent indexOfObject:a[@"id"]], y = [self.recent indexOfObject:b[@"id"]];
        if (x == y) return NSOrderedSame;
        if (x == NSNotFound) return NSOrderedDescending;
        if (y == NSNotFound) return NSOrderedAscending;
        return x < y ? NSOrderedAscending : NSOrderedDescending;
    }];
    [top addObjectsFromArray:rest];
    _results = top;
    _emptyLabel.hidden = top.count > 0;
    _countLabel.stringValue = [NSString stringWithFormat:_zh ? @"%ld 项结果" : (top.count == 1 ? @"%ld result" : @"%ld results"),(long)top.count];
    [_table reloadData];
    if (top.count) {
        [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:0] byExtendingSelection:NO];
        [_table scrollRowToVisible:0];
    }
}
- (void)controlTextDidChange:(NSNotification *)notification {
    if (!_panel || (notification.object && notification.object != _field)) return;
    _pendingEnter = NO;
    _waiting = YES;
    _revision++;
    emitOps([NSString stringWithFormat:@"query:%@:%lu:%@",_searchToken,(unsigned long)_revision,_field.stringValue]);
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)textView doCommandBySelector:(SEL)sel {
    if (textView.hasMarkedText || control != _field || [(NSTextView *)_field.currentEditor hasMarkedText]) return NO;
    if (sel == @selector(cancelOperation:)) { [self closeSearch]; return YES; }
    if (sel == @selector(insertNewline:)) { if (_waiting) _pendingEnter = YES; else [self choose]; return YES; }
    if (sel != @selector(moveUp:) && sel != @selector(moveDown:)) return NO;
    NSInteger row = MAX(0,MIN((NSInteger)_results.count-1,_table.selectedRow+(sel==@selector(moveUp:)?-1:1)));
    if (_results.count) {
        [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:row] byExtendingSelection:NO];
        [_table scrollRowToVisible:row];
    }
    return YES;
}
- (void)openRow:(NSTableView *)table {
    if (table == _table && table.clickedRow >= 0 && table.clickedRow == table.selectedRow) [self choose];
}
- (void)choose {
    if (!_panel || _waiting || [(NSTextView *)_field.currentEditor hasMarkedText]) return;
    NSInteger index = _table.selectedRow;
    if (index<0 || index>=_results.count) return;
    NSString *key = _results[index][@"id"];
    [_recent removeObject:key];
    [_recent insertObject:key atIndex:0];
    if (_recent.count>15) [_recent removeLastObject];
    emitOps([NSString stringWithFormat:@"pick:%@:%@",_searchToken,key]);
    _searchToken = nil;
    [self closeSearch];
}
- (void)closeSearch {
    if (!_panel) return;
    _panel.delegate = nil;
    [_window removeChildWindow:_panel];
    [_panel orderOut:nil];
    _countLabel = nil; _emptyLabel = nil;
    _panel = nil; _table = nil; _field = nil; _catalog = nil; _results = nil;
    if (NSApp.active && (!NSApp.keyWindow || NSApp.keyWindow == _window)) {
        [_window makeKeyWindow];
        if (_previous) [_window makeFirstResponder:_previous];
    }
    if (_searchToken) emitOps([@"dismiss:" stringByAppendingString:_searchToken]);
    _searchToken = nil;
}
- (void)windowDidResignKey:(NSNotification *)note {
    if (note.object != _panel) return;
    NSPanel *panel = _panel;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self.panel != panel || panel.keyWindow || panel.attachedSheet) return;
        if (NSApp.active && [(NSTextView *)self.field.currentEditor hasMarkedText]) return;
        [self closeSearch];
    });
}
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
- (void)closeBanner {
    [_bannerTimer invalidate];
    _bannerTimer = nil;
    if (!_banner) return;
    [_window removeChildWindow:_banner];
    [_banner orderOut:nil];
    _banner = nil;
}
- (void)notify:(NSDictionary *)d {
    if (![NSBundle.mainBundle.bundlePath.pathExtension isEqual:@"app"]) { emitOps(@"notify:unsupported"); return; }
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert completionHandler:^(BOOL ok, NSError *err) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!ok) { emitOps(@"notify:denied"); return; }
            if (!d[@"body"]) { emitOps(@"notify:enabled"); return; }
            UNMutableNotificationContent *msg = [UNMutableNotificationContent new];
            msg.title = [d[@"title"] isKindOfClass:NSString.class] && [d[@"title"] length] ? d[@"title"] : @"Ops Workbench";
            msg.body = d[@"body"];
            [center addNotificationRequest:[UNNotificationRequest requestWithIdentifier:NSUUID.UUID.UUIDString content:msg trigger:nil] withCompletionHandler:nil];
        });
    }];
}
- (void)showToast:(NSDictionary *)d {
    NSString *title = [d[@"title"] isKindOfClass:NSString.class] ? d[@"title"] : @"";
    NSString *body = [d[@"body"] isKindOfClass:NSString.class] ? d[@"body"] : @"";
    NSString *tone = [d[@"tone"] isKindOfClass:NSString.class] ? d[@"tone"] : @"info";
    if (!title.length && !body.length) return;
    if (!title.length) { title = body; body = @""; }
    // 应用未聚焦且为 .app 包时，同时发系统通知中心。
    if ([_state[@"notify"] boolValue] && !NSApp.active && [NSBundle.mainBundle.bundlePath.pathExtension isEqual:@"app"]) {
        [self notify:@{ @"title": title, @"body": body.length ? body : title }];
    }
    if (!_window) return;
    [self closeBanner];

    CGFloat w = 316;
    CGFloat padX = 14, padY = 11, iconSize = 18, gap = 10;
    CGFloat textW = w - padX * 2 - iconSize - gap;

    NSTextField *titleLabel = [NSTextField wrappingLabelWithString:title];
    titleLabel.font = [NSFont systemFontOfSize:13 weight:NSFontWeightSemibold];
    titleLabel.textColor = NSColor.labelColor;
    titleLabel.maximumNumberOfLines = 2;
    titleLabel.preferredMaxLayoutWidth = textW;
    NSSize titleSize = [titleLabel sizeThatFits:NSMakeSize(textW, 44)];

    NSTextField *bodyLabel = nil;
    NSSize bodySize = NSZeroSize;
    if (body.length) {
        bodyLabel = [NSTextField wrappingLabelWithString:body];
        bodyLabel.font = [NSFont systemFontOfSize:11.5 weight:NSFontWeightRegular];
        bodyLabel.textColor = NSColor.secondaryLabelColor;
        bodyLabel.maximumNumberOfLines = 3;
        bodyLabel.preferredMaxLayoutWidth = textW;
        bodySize = [bodyLabel sizeThatFits:NSMakeSize(textW, 56)];
    }

    CGFloat contentH = titleSize.height + (bodyLabel ? (3 + bodySize.height) : 0);
    CGFloat h = MAX(46, ceil(contentH + padY * 2));

    NSRect win = _window.frame;
    CGFloat topInset = _window.toolbar ? 64 : 44;
    NSRect frame = NSMakeRect(NSMaxX(win) - w - 16, NSMaxY(win) - topInset - h, w, h);

    NSPanel *banner = [[NSPanel alloc] initWithContentRect:frame
                                                 styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
    banner.releasedWhenClosed = NO;
    banner.opaque = NO;
    banner.backgroundColor = NSColor.clearColor;
    banner.hasShadow = !hasNativeGlass(YES);
    banner.ignoresMouseEvents = YES;
    banner.hidesOnDeactivate = NO;
    banner.appearance = _window.appearance;

    NSView *content = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, w, h)];
    NSString *symName = [tone isEqual:@"success"] ? @"checkmark.circle.fill"
        : [tone isEqual:@"error"] ? @"xmark.circle.fill"
        : [tone isEqual:@"warning"] ? @"exclamationmark.triangle.fill"
        : @"info.circle.fill";
    NSColor *tint = [tone isEqual:@"success"] ? NSColor.systemGreenColor
        : [tone isEqual:@"error"] ? NSColor.systemRedColor
        : [tone isEqual:@"warning"] ? NSColor.systemOrangeColor
        : NSColor.controlAccentColor;

    NSImage *img = symbol(symName, title);
    if (@available(macOS 11, *)) {
        NSImageSymbolConfiguration *cfg = [NSImageSymbolConfiguration configurationWithPointSize:16 weight:NSFontWeightMedium];
        img = [img imageWithSymbolConfiguration:cfg] ?: img;
    }
    NSImageView *iconView = [[NSImageView alloc] initWithFrame:NSMakeRect(padX, h - padY - iconSize, iconSize, iconSize)];
    iconView.image = img;
    iconView.contentTintColor = tint;
    [content addSubview:iconView];

    CGFloat textX = padX + iconSize + gap;
    CGFloat titleY = h - padY - titleSize.height;
    titleLabel.frame = NSMakeRect(textX, titleY, textW, titleSize.height);
    [content addSubview:titleLabel];
    if (bodyLabel) {
        bodyLabel.frame = NSMakeRect(textX, titleY - 3 - bodySize.height, textW, bodySize.height);
        [content addSubview:bodyLabel];
    }

    NSView *shellView = material(content, 14, YES);
    if (!hasNativeGlass(YES)) {
        shellView.layer.borderWidth = 0.5;
        shellView.layer.borderColor = [NSColor.separatorColor colorWithAlphaComponent:0.5].CGColor;
    }
    banner.contentView = shellView;
    [banner invalidateShadow];
    banner.alphaValue = 0;

    _banner = banner;
    [_window addChildWindow:banner ordered:NSWindowAbove];
    [banner orderFront:nil];
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
        ctx.duration = 0.16;
        banner.animator.alphaValue = 1;
    } completionHandler:nil];

    BOOL isError = [tone isEqual:@"error"] || [tone isEqual:@"warning"];
    NSTimeInterval ttl = [d[@"brief"] boolValue] ? 1.5 : (isError ? 5.5 : 3.2);
    __weak OpsShell *weakSelf = self;
    _bannerTimer = [NSTimer scheduledTimerWithTimeInterval:ttl repeats:NO block:^(NSTimer *timer) {
        OpsShell *strong = weakSelf;
        if (!strong || strong.banner != banner) return;
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
            ctx.duration = 0.2;
            banner.animator.alphaValue = 0;
        } completionHandler:^{
            if (strong.banner == banner) [strong closeBanner];
        }];
    }];
}
- (void)showAlert:(NSDictionary *)d {
    if (!_window) {
        emitOps([NSString stringWithFormat:@"alert:%@:cancel", d[@"token"] ?: @""]);
        return;
    }
    NSString *token = [d[@"token"] isKindOfClass:NSString.class] ? d[@"token"] : @"";
    NSAlert *alert = [NSAlert new];
    alert.messageText = [d[@"title"] isKindOfClass:NSString.class] ? d[@"title"] : @"";
    alert.informativeText = [d[@"description"] isKindOfClass:NSString.class] ? d[@"description"] : @"";
    BOOL danger = [d[@"danger"] boolValue];
    alert.alertStyle = danger ? NSAlertStyleCritical : NSAlertStyleInformational;
    NSString *confirmTitle = [d[@"confirm"] isKindOfClass:NSString.class] && [d[@"confirm"] length]
        ? d[@"confirm"] : (_zh ? @"确定" : @"Confirm");
    NSString *cancelTitle = [d[@"cancel"] isKindOfClass:NSString.class] && [d[@"cancel"] length]
        ? d[@"cancel"] : (_zh ? @"取消" : @"Cancel");
    NSButton *confirmBtn = [alert addButtonWithTitle:confirmTitle];
    NSButton *cancelBtn = [alert addButtonWithTitle:cancelTitle];
    if (danger) {
        if (@available(macOS 11, *)) {
            confirmBtn.hasDestructiveAction = YES;
        }
        // 危险删除确认框：默认回车落在「取消」，防止误按回车直接删除。
        confirmBtn.keyEquivalent = @"";
        cancelBtn.keyEquivalent = @"\r";
    }
    [alert beginSheetModalForWindow:_window completionHandler:^(NSModalResponse response) {
        NSString *res = (response == NSAlertFirstButtonReturn) ? @"ok" : @"cancel";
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
    if ([kind isEqual:@"state"]) {
        _state = d;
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
        _window.titleVisibility = NSWindowTitleHidden;
        _window.title = title.length ? title : @"Ops Workbench";
        if (@available(macOS 11,*)) _window.subtitle = @"";
    } else if ([kind isEqual:@"drag"]) return beginPromise(_window,d);
    else if ([kind isEqual:@"dropResult"]) [promises[d[@"token"]] finish:[d[@"ok"] boolValue]];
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
    } else if ([kind isEqual:@"toast"]) [self showToast:d];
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
    [self closePreview];
    [self closeBanner];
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
    shell.status = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    shell.status.button.image = [shell icon:@"monitor"];
    if (!shell.status.button.image) shell.status.button.title = @"OPS";
    shell.status.button.toolTip = @"Ops Workbench";
    shell.status.menu = [NSMenu new];
    shell.status.menu.delegate = shell;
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
