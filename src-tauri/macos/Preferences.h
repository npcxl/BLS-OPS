// NSWindowController owns presentation only. Settings and permissions remain in their stores.
@interface OpsPreferences : NSWindowController <NSToolbarDelegate>
@property(copy) NSDictionary *snapshot, *tools;
@property(copy) NSString *category;
@property BOOL zh;
@end

@implementation OpsPreferences
- (NSArray *)toolbarDefaultItemIdentifiers:(NSToolbar *)bar {
    return @[@"settings",@"permissions",@"memory",@"mcp",@"terminal"];
}
- (NSArray *)toolbarAllowedItemIdentifiers:(NSToolbar *)bar { return [self toolbarDefaultItemIdentifiers:bar]; }
- (NSArray *)toolbarSelectableItemIdentifiers:(NSToolbar *)bar { return [self toolbarDefaultItemIdentifiers:bar]; }
- (void)labelItem:(NSToolbarItem *)item {
    NSUInteger i = [[self toolbarDefaultItemIdentifiers:self.window.toolbar] indexOfObject:item.itemIdentifier];
    if (i == NSNotFound) return;
    item.label = (_zh ? @[@"通用",@"权限",@"记忆",@"MCP",@"终端"] :
        @[@"General",@"Permissions",@"Memory",@"MCP",@"Terminal"])[i];
    item.image = symbol(@[@"gearshape",@"lock.shield",@"book.closed",@"puzzlepiece.extension",@"terminal"][i],item.label);
    item.toolTip = item.label;
}
- (NSToolbarItem *)toolbar:(NSToolbar *)toolbar itemForItemIdentifier:(NSString *)identifier willBeInsertedIntoToolbar:(BOOL)insert {
    NSToolbarItem *item = [[NSToolbarItem alloc] initWithItemIdentifier:identifier];
    item.target = self;
    item.action = @selector(page:);
    [self labelItem:item];
    return item;
}
- (instancetype)init {
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,570,260)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskMiniaturizable
        backing:NSBackingStoreBuffered defer:NO];
    if (!(self = [super initWithWindow:window])) return nil;
    window.releasedWhenClosed = NO;
    _category = @"settings";
    NSToolbar *bar = [[NSToolbar alloc] initWithIdentifier:@"com.bls.ops.preferences"];
    bar.delegate = self;
    bar.displayMode = NSToolbarDisplayModeIconAndLabel;
    window.toolbar = bar;
    if (@available(macOS 11,*)) window.toolbarStyle = NSWindowToolbarStylePreference;
    [window center];
    return self;
}
- (void)page:(NSToolbarItem *)sender { [self display:sender.itemIdentifier]; }
- (void)action:(NSControl *)control {
    NSString *key = control.identifier;
    if ([control isKindOfClass:NSSegmentedControl.class]) {
        NSInteger index = [(NSSegmentedControl *)control selectedSegment];
        if (index < 0 || index >= 3) return;
        NSArray *values = [key isEqual:@"theme"] ? @[@"system",@"light",@"dark"] : @[@"readonly",@"ask",@"full"];
        key = [NSString stringWithFormat:@"%@:%@",key,values[index]];
    } else if ([key isEqual:@"language"]) {
        NSString *lang = [(NSPopUpButton *)control selectedItem].representedObject;
        if (!lang) return;
        key = [@"language:" stringByAppendingString:lang];
    } else if ([key hasPrefix:@"tool:"]) {
        key = [NSString stringWithFormat:@"%@:%ld",key,(long)[(NSButton *)control state]];
    } else if ([key hasPrefix:@"advanced:"]) {
        [self.window orderOut:nil];
        emitOps(@"show");
    }
    emitOps(key);
}
- (NSButton *)button:(NSString *)key title:(NSString *)title {
    NSButton *b = [NSButton buttonWithTitle:title target:self action:@selector(action:)];
    b.identifier = key;
    return b;
}
- (NSButton *)toggle:(NSString *)key title:(NSString *)title checked:(BOOL)checked {
    NSButton *b = [NSButton checkboxWithTitle:title target:self action:@selector(action:)];
    b.identifier = key;
    b.state = checked ? NSControlStateValueOn : NSControlStateValueOff;
    return b;
}
- (NSSegmentedControl *)choice:(NSString *)key title:(NSString *)label options:(NSArray *)options values:(NSArray *)values {
    NSSegmentedControl *control = [NSSegmentedControl segmentedControlWithLabels:options
        trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(action:)];
    control.identifier = key;
    [control setAccessibilityLabel:label];
    NSUInteger index = [values indexOfObject:_snapshot[key] ?: @""];
    control.selectedSegment = index == NSNotFound ? -1 : (NSInteger)index;
    return control;
}
- (void)display:(NSString *)category {
    if (![[self toolbarDefaultItemIdentifiers:self.window.toolbar] containsObject:category]) return;
    _category = category;
    _zh = [_snapshot[@"language"] hasPrefix:@"zh"];
    NSWindow *window = self.window;
    window.title = _zh ? @"设置" : @"Settings";
    window.toolbar.selectedItemIdentifier = category;
    for (NSToolbarItem *item in window.toolbar.items) [self labelItem:item];
    NSMutableArray *rows = [NSMutableArray array];
    if ([category isEqual:@"settings"]) {
        [rows addObject:[self choice:@"theme" title:_zh?@"外观":@"Appearance"
            options:_zh?@[@"跟随系统",@"浅色",@"深色"]:@[@"System",@"Light",@"Dark"] values:@[@"system",@"light",@"dark"]]];
        NSPopUpButton *languages = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
        languages.target = self;
        languages.identifier = @"language";
        languages.action = @selector(action:);
        [languages setAccessibilityLabel:_zh?@"语言":@"Language"];
        for (NSArray *pair in _snapshot[@"languages"]) {
            [languages addItemWithTitle:pair[1]];
            languages.lastItem.representedObject = pair[0];
            if ([pair[0] isEqual:_snapshot[@"language"]]) [languages selectItem:languages.lastItem];
        }
        [rows addObject:languages];
        [rows addObject:[self toggle:@"glass" title:_zh?@"使用系统透明材质":@"System materials" checked:[_snapshot[@"glass"] boolValue]]];
        [rows addObject:[self toggle:@"notify" title:_zh?@"任务通知":@"Task notifications" checked:[_snapshot[@"notify"] boolValue]]];
    } else if ([category isEqual:@"permissions"]) {
        NSString *label = _zh?@"新任务默认权限":@"Default permissions for new tasks";
        [rows addObject:[NSTextField labelWithString:label]];
        [rows addObject:[self choice:@"permission" title:label options:_zh?@[@"只读",@"按需确认",@"完全访问"]:@[@"Read only",@"Ask",@"Full access"]
            values:@[@"readonly",@"ask",@"full"]]];
        [rows addObject:[NSTextField labelWithString:_zh?@"已有任务和服务器的覆盖设置保持不变。":@"Existing task and server overrides are unchanged."]];
    } else if ([category isEqual:@"memory"]) {
        [rows addObject:[self toggle:@"memory" title:_zh?@"启用记忆":@"Enable memory" checked:[_snapshot[@"memory"] boolValue]]];
    } else if ([category isEqual:@"mcp"]) {
        [rows addObject:[NSTextField labelWithString:_zh?@"当前会话的 MCP 连接":@"MCP connections for this conversation"]];
        for (NSDictionary *tool in _tools[@"rows"]) {
            NSButton *toggle = [self toggle:[@"tool:" stringByAppendingString:tool[@"token"]] title:tool[@"name"] checked:[tool[@"enabled"] boolValue]];
            toggle.enabled = [tool[@"available"] boolValue];
            [rows addObject:toggle];
        }
        if (![_tools[@"rows"] count]) [rows addObject:[NSTextField labelWithString:_zh?@"暂无可用连接":@"No available connections"]];
    } else {
        [rows addObject:[self button:@"terminalFont" title:_zh?@"终端字体…":@"Terminal Font…"]];
        [rows addObject:[self button:@"terminalColor" title:_zh?@"选区高亮颜色…":@"Selection Color…"]];
        [rows addObject:[self button:@"resetTerminal" title:_zh?@"恢复默认字体和选区颜色":@"Reset Font and Selection Color"]];
    }
    if (![category isEqual:@"terminal"]) [rows addObject:[self button:[@"advanced:" stringByAppendingString:category]
        title:_zh?@"在工作台中管理详细配置…":@"Manage Details in Workbench…"]];
    NSStackView *stack = [NSStackView new];
    stack.orientation = NSUserInterfaceLayoutOrientationVertical;
    stack.alignment = NSLayoutAttributeLeading;
    stack.distribution = NSStackViewDistributionGravityAreas;
    for (NSView *row in rows) [stack addView:row inGravity:NSStackViewGravityTop];
    stack.spacing = 14;
    stack.edgeInsets = NSEdgeInsetsMake(22,28,22,28);
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:window.contentView.bounds];
    scroll.hasVerticalScroller = YES;
    NSSize size = stack.fittingSize;
    size.width = MAX(size.width,NSWidth(scroll.contentView.bounds));
    size.height = MAX(size.height,NSHeight(scroll.contentView.bounds));
    stack.frame = (NSRect){NSZeroPoint,size};
    scroll.documentView = stack;
    [scroll.contentView scrollToPoint:NSMakePoint(0,MAX(0,size.height-NSHeight(scroll.contentView.bounds)))];
    window.contentView = scroll;
}
@end
