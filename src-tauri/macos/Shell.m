#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#import <Quartz/Quartz.h>
#import <QuartzCore/QuartzCore.h>

#import <UserNotifications/UserNotifications.h>

typedef void (*Action)(const char *);
static Action sendAction;
static void emitOps(NSString *value) { if (value && sendAction) sendAction(value.UTF8String); }
static NSImage *symbol(NSString *name, NSString *text) {
    if (@available(macOS 11, *)) return [NSImage imageWithSystemSymbolName:name accessibilityDescription:text];
    return nil;
}
static NSView *material(NSView *content, CGFloat radius, BOOL transparent) {
    NSView *v = content;
    if (transparent && !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceTransparency) {
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
        if (@available(macOS 26, *)) {
            NSGlassEffectView *g = [[NSGlassEffectView alloc] initWithFrame:content.frame];
            g.cornerRadius = radius;
            g.contentView = content;
            return g;
        }
#endif
        NSVisualEffectView *effect = [[NSVisualEffectView alloc] initWithFrame:content.frame];
        effect.material = NSVisualEffectMaterialSidebar;
        effect.blendingMode = NSVisualEffectBlendingModeBehindWindow;
        effect.state = NSVisualEffectStateFollowsWindowActiveState;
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

@interface OpsPanel : NSPanel
@end
@implementation OpsPanel
- (BOOL)canBecomeKeyWindow { return YES; }
@end
@interface OpsShell : NSObject <NSToolbarDelegate,NSSearchFieldDelegate,NSTableViewDataSource,NSTableViewDelegate,NSWindowDelegate,NSMenuDelegate>
@property(weak) NSWindow *window;
@property(strong) OpsRail *rail;
@property(strong) NSStatusItem *status;
@property(copy) NSDictionary *state, *monitor;
@property(strong) NSPanel *panel, *preview, *banner;
@property(strong) NSTimer *bannerTimer;
@property(strong) NSSearchField *field;
@property(strong) NSTableView *table;
@property(copy) NSArray *results, *catalog;
@property(strong) NSMutableArray *recent;
@property(weak) NSResponder *previous;
@property(strong) NSURL *cache;
@property(strong) QLPreviewView *quick;
@property(strong) NSMutableDictionary<NSString *,NSView *> *surfaces;
@property(strong) NSMenu *appMenu;
@property(copy) NSDictionary *frames;
@property BOOL paused;
@property BOOL ready;
@property BOOL zh;
@property BOOL glass;

@property(strong) NSProgressIndicator *progress;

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
        @"glass":@"透明效果",@"notify":@"系统通知",@"share":@"共享所选文本"}
      : @{@"mode":@"Mode",@"work":@"Work Mode",@"ops":@"OPS Workbench",@"search":@"Global Search",@"new":@"New Task",@"theme":@"Appearance",@"language":@"Language",
        @"pin":@"Always on Top",@"panel":@"Right Panel",@"history":@"Task History",@"sidebar":@"Sidebar",@"settings":@"Settings",
        @"show":@"Open Window",@"quit":@"Quit OPS",@"ssh":@"New SSH Connection",@"monitor":@"Service Monitor",
        @"security":@"Security Center",@"automations":@"Automations",@"chat":@"Quick Chat",@"pause":_paused?@"Resume Menu Updates":@"Pause Menu Updates",
        @"glass":@"Transparency",@"notify":@"System Notifications",@"share":@"Share Selection"};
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
    if ([key isEqual:@"pause"]) { _paused = !_paused; return; }
    if ([key isEqual:@"quit"]) { emitOps(key); return; }
    if ([key isEqual:@"show"] || [@[@"chat",@"monitor",@"ssh",@"security",@"automations",@"new",@"search",@"settings",@"work",@"ops"] containsObject:key]) emitOps(@"show");
    if ([key isEqual:@"show"]) return;
    if ([key isEqual:@"pin"]) {
        _window.level = _window.level == NSFloatingWindowLevel ? NSNormalWindowLevel : NSFloatingWindowLevel;
        key = _window.level == NSFloatingWindowLevel ? @"pin:on" : @"pin:off";
    }
    if ([key isEqual:@"mode"]) key = [sender selectedSegment] == 0 ? @"work" : @"ops";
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
    // macOS 规范：OPS 模式下只要当前模块有侧栏，切换按钮始终常驻工具栏左侧（不再展开后消失）。
    if (!isWork && [_state[@"hasSide"] boolValue]) [ids addObject:@"sidebar"];
    [ids addObject:NSToolbarFlexibleSpaceItemIdentifier];
    if (!isWork) [ids addObject:@"ssh"];
    [ids addObjectsFromArray:@[@"search",@"pin"]];
    if ([_state[@"hasPanel"] boolValue]) [ids addObject:@"panel"];
    if (isWork) [ids addObject:@"history"];
    [ids addObjectsFromArray:@[NSToolbarSpaceItemIdentifier, @"theme", NSToolbarSpaceItemIdentifier, @"language"]];
    return ids;
}
- (NSArray *)toolbarAllowedItemIdentifiers:(NSToolbar *)bar {
    return @[@"mode",@"sidebar",@"ssh",@"new",NSToolbarFlexibleSpaceItemIdentifier,@"search",@"theme",@"language",@"pin",@"panel",@"history",@"settings",NSToolbarSpaceItemIdentifier];
}
- (NSToolbarItem *)toolbar:(NSToolbar *)bar itemForItemIdentifier:(NSString *)key willBeInsertedIntoToolbar:(BOOL)insert {
    Class type = ([key isEqual:@"theme"] || [key isEqual:@"language"]) ? NSMenuToolbarItem.class : NSToolbarItem.class;
    NSToolbarItem *item = [[type alloc] initWithItemIdentifier:key];
    item.autovalidates = NO;
    [self configure:item];
    return item;
}
- (void)configure:(NSToolbarItem *)item {
    NSString *key = item.itemIdentifier;
    NSString *label = self.labels[key];
    if (!label) return;
    item.label = item.paletteLabel = item.toolTip = label;
    item.enabled = ![key isEqual:@"panel"] || [_state[@"hasPanel"] boolValue];
    if ([key isEqual:@"sidebar"]) item.enabled = ![_state[@"work"] boolValue] && [_state[@"hasSide"] boolValue];
    if ([key isEqual:@"mode"]) {
        NSSegmentedControl *control = (id)item.view;
        if (!control) {
            control = [NSSegmentedControl segmentedControlWithLabels:@[@"Work",@"OPS"] trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(act:)];
            control.identifier = key;
            control.segmentStyle = NSSegmentStyleTexturedRounded;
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
        dropdown.image = [self icon:key];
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
    NSButton *button = [self icon:key] ? [NSButton buttonWithImage:[self icon:key] target:self action:@selector(act:)] :
        [NSButton buttonWithTitle:label target:self action:@selector(act:)];
    button.bezelStyle = NSBezelStyleTexturedRounded;
    button.identifier = key;
    button.toolTip = label;
    button.enabled = item.enabled;
    if ([@[@"panel",@"pin",@"sidebar"] containsObject:key]) {
        [button setButtonType:NSButtonTypePushOnPushOff];
        button.state = [_state[key] boolValue];
    }
    [button sizeToFit];
    item.view = button;
}
- (void)updateToolbar {
    if (!_ready) {
        NSRect frame = _window.frame;
        BOOL fullScreen = (_window.styleMask & NSWindowStyleMaskFullScreen) != 0;
        _window.styleMask &= ~NSWindowStyleMaskFullSizeContentView;
        _window.titlebarAppearsTransparent = NO;
        _window.titleVisibility = NSWindowTitleHidden;
        if (@available(macOS 11,*)) {
            _window.toolbarStyle = NSWindowToolbarStyleUnified;
            _window.titlebarSeparatorStyle = NSTitlebarSeparatorStyleNone;
        }
        NSToolbar *bar = [[NSToolbar alloc] initWithIdentifier:@"com.bls.ops.toolbar"];
        bar.delegate = self;
        bar.displayMode = NSToolbarDisplayModeIconOnly;
        bar.allowsUserCustomization = NO;
        bar.autosavesConfiguration = NO;
        _window.toolbar = bar;
        // Attaching a toolbar normally grows the window downwards. Keep the
        // original outer frame and reserve space for the Dock on small screens.
        if (!fullScreen && _window.screen) {
            NSRect visible = _window.screen.visibleFrame;
            frame.size.height = MIN(frame.size.height, NSHeight(visible));
            frame.origin.y = MAX(NSMinY(visible), MIN(frame.origin.y, NSMaxY(visible) - NSHeight(frame)));
            [_window setFrame:frame display:YES];
        }
    }
    if ([_state[@"title"] isKindOfClass:NSString.class] && [_state[@"title"] length]) {
        _window.title = _state[@"title"];
    }
    NSToolbar *toolbar = _window.toolbar;
    NSArray *desired = [self toolbarDefaultItemIdentifiers:toolbar];
    if (![[toolbar.items valueForKey:@"itemIdentifier"] isEqualToArray:desired]) {
        while (toolbar.items.count) [toolbar removeItemAtIndex:toolbar.items.count-1];
        for (NSString *key in desired) [toolbar insertItemWithItemIdentifier:key atIndex:toolbar.items.count];
    } else for (NSToolbarItem *i in toolbar.items) [self configure:i];
    if (!_appMenu && NSApp.mainMenu) {
        _appMenu = [NSMenu new];
        NSMenuItem *root = [[NSMenuItem alloc] initWithTitle:@"OPS" action:nil keyEquivalent:@""];
        _appMenu.title = @"OPS";
        root.submenu = _appMenu;
        [NSApp.mainMenu insertItem:root atIndex:MIN(2,NSApp.mainMenu.numberOfItems)];
    }
    _appMenu.autoenablesItems = NO;
    [_appMenu removeAllItems];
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
    NSMenuItem *sideItem = [self item:@"sidebar" label:nil];
    sideItem.enabled = !isWork && [_state[@"hasSide"] boolValue];
    sideItem.state = (!isWork && [_state[@"sidebar"] boolValue]) ? NSControlStateValueOn : NSControlStateValueOff;
    [_appMenu addItem:sideItem];
    [_appMenu addItem:[self item:@"share" label:nil]];
    NSMenuItem *settingsItem = [self item:@"settings" label:nil];
    settingsItem.keyEquivalent = @",";
    settingsItem.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    [_appMenu addItem:settingsItem];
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
        v.frame = rect;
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
    if (_panel.visible) return;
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
    _panel.hasShadow = YES;
    _panel.appearance = _window.appearance;
    _panel.animationBehavior = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion ? NSWindowAnimationBehaviorNone : NSWindowAnimationBehaviorUtilityWindow;
    NSView *content = [[NSView alloc] initWithFrame:NSMakeRect(0,0,w,h)];
    _field = [[NSSearchField alloc] initWithFrame:NSMakeRect(16,h-54,w-32,36)];
    _field.font = [NSFont systemFontOfSize:19];
    _field.bordered = NO;
    _field.focusRingType = NSFocusRingTypeNone;
    _field.drawsBackground = NO;
    _field.placeholderString = _zh ? @"搜索服务器、任务、文件与操作" : @"Search servers, tasks, files and actions";
    _field.delegate = self;
    [content addSubview:_field];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(12,38,w-24,h-100)];
    scroll.drawsBackground = NO;
    scroll.hasVerticalScroller = YES;
    _table = [[NSTableView alloc] initWithFrame:scroll.bounds];
    _table.headerView = nil;
    _table.backgroundColor = NSColor.clearColor;
    _table.rowHeight = 35;
    _table.selectionHighlightStyle = NSTableViewSelectionHighlightStyleRegular;
    _table.delegate = self;
    _table.dataSource = self;
    _table.target = self;
    _table.action = @selector(choose);
    for (NSString *key in @[@"title",@"category"]) {
        NSTableColumn *col = [[NSTableColumn alloc] initWithIdentifier:key];
        col.width = [key isEqual:@"title"] ? w-210 : 150;
        [_table addTableColumn:col];
    }
    scroll.documentView = _table;
    [content addSubview:scroll];
    NSTextField *hint = [NSTextField labelWithString:_zh ? @"↑ ↓  选择      ↩  打开      Esc  关闭" : @"↑ ↓  Select      ↩  Open      Esc  Dismiss"];
    hint.textColor = NSColor.secondaryLabelColor;
    hint.frame = NSMakeRect(24,10,w-48,18);
    [content addSubview:hint];
    _panel.contentView = material(content,20,_glass);
    [_window addChildWindow:_panel ordered:NSWindowAbove];
    [_panel makeKeyAndOrderFront:nil];
    [_panel makeFirstResponder:_field];
    [self filter];
}
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table { return _results.count; }
- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    NSTextField *text = [NSTextField labelWithString:_results[row][column.identifier] ?: @""];
    BOOL category = [column.identifier isEqual:@"category"];
    text.lineBreakMode = NSLineBreakByTruncatingTail;
    text.alignment = category ? NSTextAlignmentRight : NSTextAlignmentLeft;
    text.textColor = category ? NSColor.secondaryLabelColor : NSColor.labelColor;
    text.font = [NSFont systemFontOfSize:category ? 12 : 14];
    return text;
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
    [top sortUsingComparator:^NSComparisonResult(NSDictionary *a, NSDictionary *b) {
        return [@([self.recent indexOfObject:a[@"id"]]) compare:@([self.recent indexOfObject:b[@"id"]])];
    }];
    [top addObjectsFromArray:rest];
    _results = top;
    [_table reloadData];
    if (top.count) {
        [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:0] byExtendingSelection:NO];
        [_table scrollRowToVisible:0];
    }
}
- (void)controlTextDidChange:(NSNotification *)notification {
    if (_panel) {
        _results = @[];
        [_table reloadData];
        emitOps([@"query:" stringByAppendingString:_field.stringValue]);
    }
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)textView doCommandBySelector:(SEL)sel {
    if (textView.hasMarkedText) return NO;
    if (sel == @selector(cancelOperation:)) { [self closeSearch]; return YES; }
    if (sel == @selector(insertNewline:)) { [self choose]; return YES; }
    if (sel != @selector(moveUp:) && sel != @selector(moveDown:)) return NO;
    NSInteger row = MAX(0,MIN((NSInteger)_results.count-1,_table.selectedRow+(sel==@selector(moveUp:)?-1:1)));
    if (_results.count) {
        [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:row] byExtendingSelection:NO];
        [_table scrollRowToVisible:row];
    }
    return YES;
}
- (void)choose {
    NSInteger index = _table.selectedRow;
    if (index<0 || index>=_results.count) return;
    NSString *key = _results[index][@"id"];
    [_recent removeObject:key];
    [_recent insertObject:key atIndex:0];
    if (_recent.count>15) [_recent removeLastObject];
    emitOps([@"pick:" stringByAppendingString:key]);
    [self closeSearch];
}
- (void)closeSearch {
    if (!_panel) return;
    _panel.delegate = nil;
    [_window removeChildWindow:_panel];
    [_panel orderOut:nil];
    _panel = nil; _table = nil; _field = nil; _catalog = nil; _results = nil;
    if (NSApp.active) { [_window makeKeyWindow]; if (_previous) [_window makeFirstResponder:_previous]; }
    emitOps(@"dismiss");
}
- (void)windowDidResignKey:(NSNotification *)note { if (note.object == _panel) [self closeSearch]; }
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
- (NSMenu *)popupItems:(NSArray *)rows {
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    for (NSDictionary *r in rows) {
        if ([r[@"separator"] boolValue]) { [menu addItem:NSMenuItem.separatorItem]; continue; }
        NSString *title = [r[@"title"] isKindOfClass:NSString.class] ? r[@"title"] : @"";
        NSMenuItem *i = [self item:[@"context:" stringByAppendingString:r[@"id"]] label:title];
        BOOL disabled = [r[@"disabled"] boolValue];
        BOOL danger = [r[@"danger"] boolValue];
        i.enabled = !disabled;
        i.toolTip = r[@"reason"];
        i.state = [r[@"checked"] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
        if (danger && title.length) {
            NSColor *color = disabled ? NSColor.tertiaryLabelColor : NSColor.systemRedColor;
            NSDictionary *attrs = @{
                NSForegroundColorAttributeName: color,
                NSFontAttributeName: [NSFont menuFontOfSize:0],
            };
            i.attributedTitle = [[NSAttributedString alloc] initWithString:title attributes:attrs];
        }
        if ([r[@"children"] count]) i.submenu = [self popupItems:r[@"children"]];
        [menu addItem:i];
    }
    return menu;
}
- (void)closeBanner {
    [_bannerTimer invalidate];
    _bannerTimer = nil;
    if (!_banner) return;
    [_window removeChildWindow:_banner];
    [_banner orderOut:nil];
    _banner = nil;
}
- (void)showToast:(NSDictionary *)d {
    NSString *title = [d[@"title"] isKindOfClass:NSString.class] ? d[@"title"] : @"";
    NSString *body = [d[@"body"] isKindOfClass:NSString.class] ? d[@"body"] : @"";
    NSString *tone = [d[@"tone"] isKindOfClass:NSString.class] ? d[@"tone"] : @"info";
    if (!title.length && !body.length) return;
    if (!title.length) { title = body; body = @""; }
    // 应用未聚焦且为 .app 包时，同时发系统通知中心。
    if (!NSApp.active && [NSBundle.mainBundle.bundlePath.pathExtension isEqual:@"app"]) {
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
    banner.hasShadow = YES;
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
    shellView.layer.borderWidth = 0.5;
    shellView.layer.borderColor = [NSColor.separatorColor colorWithAlphaComponent:0.5].CGColor;
    banner.contentView = shellView;
    banner.alphaValue = 0;

    _banner = banner;
    [_window addChildWindow:banner ordered:NSWindowAbove];
    [banner orderFront:nil];
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
        ctx.duration = 0.16;
        banner.animator.alphaValue = 1;
    } completionHandler:nil];

    BOOL isError = [tone isEqual:@"error"] || [tone isEqual:@"warning"];
    NSTimeInterval ttl = isError ? 5.5 : 3.2;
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
- (BOOL)update:(NSDictionary *)d {
    NSString *kind = d[@"kind"];
    if ([kind isEqual:@"state"]) {
        _state = d;
        _zh = [d[@"language"] hasPrefix:@"zh"];
        [self updateToolbar];
        [self refreshAppearance];
        _ready = YES;
    } else if ([kind isEqual:@"rail"]) {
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
        if (!_ready || _window.attachedSheet) return NO;
        [self openSearch:d];
    } else if ([kind isEqual:@"dismiss"]) {
        [self closeSearch];
    } else if ([kind isEqual:@"results"]) {
        if (_panel && [_field.stringValue isEqual:d[@"query"]]) {
            _catalog = d[@"rows"];
            [self filter];
        }
    } else if ([kind isEqual:@"monitor"]) {
        _monitor = d;
        NSApp.dockTile.badgeLabel = d[@"badge"];
        double value = [d[@"progress"] doubleValue];
        if (value>=0 && !_progress) {
            _progress = [[NSProgressIndicator alloc] initWithFrame:NSMakeRect(0,0,90,12)];
            _progress.indeterminate = NO;
            _progress.controlSize = NSControlSizeSmall;
            _progress.maxValue = 1;
            NSTitlebarAccessoryViewController *vc = [NSTitlebarAccessoryViewController new];
            vc.layoutAttribute = NSLayoutAttributeRight;
            vc.view = _progress;
            [_window addTitlebarAccessoryViewController:vc];
        }
        if (value<0 && _progress) {
            for (NSTitlebarAccessoryViewController *vc in [_window.titlebarAccessoryViewControllers copy])
                if (vc.view == _progress) [vc removeFromParentViewController];
            _progress = nil;
        }
        _progress.doubleValue = value;
    } else if ([kind isEqual:@"context"]) {
        NSView *view = _window.contentView;
        CGFloat y = [d[@"y"] doubleValue];
        NSPoint point = NSMakePoint([d[@"x"] doubleValue],view.flipped ? y : NSHeight(view.bounds)-y);
        [[self popupItems:d[@"rows"]] popUpMenuPositioningItem:nil atLocation:point inView:view];
        emitOps([@"contextEnd:" stringByAppendingString:d[@"token"]]);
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
    } else if ([kind isEqual:@"notify"]) [self notify:d];
    else if ([kind isEqual:@"toast"]) [self showToast:d];
    else if ([kind isEqual:@"alert"]) [self showAlert:d];
    else return NO;
    return YES;
}
- (void)appearanceChanged:(NSNotification *)note { if (_ready) [self refreshAppearance]; }
- (void)terminate:(NSNotification *)note { [self closePreview]; [self closeBanner]; }
@end

bool ops_install(void *handle, Action callback) {
    if (!NSThread.isMainThread || !handle) return false;
    sendAction = callback;
    shell = [OpsShell new];
    shell.window = (__bridge NSWindow *)handle;
    shell.zh = [NSLocale.preferredLanguages.firstObject hasPrefix:@"zh"];
    shell.recent = [NSMutableArray array];
    shell.surfaces = [NSMutableDictionary dictionary];
    shell.status = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    shell.status.button.image = [shell icon:@"monitor"];
    if (!shell.status.button.image) shell.status.button.title = @"OPS";
    shell.status.button.toolTip = @"Ops Workbench";
    shell.status.menu = [NSMenu new];
    shell.status.menu.delegate = shell;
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
