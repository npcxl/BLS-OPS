#import "Shell.m"
#include <assert.h>
@interface OpsDelegateProbe : NSResponder <NSApplicationDelegate>
@end
@implementation OpsDelegateProbe
@end
static NSMutableArray *events;
static void record(const char *key) { [events addObject:[NSString stringWithUTF8String:key]]; }
#import <WebKit/WebKit.h>

static void checkSwitch(NSWindow *window) {
    WKWebView *web = [[WKWebView alloc] initWithFrame:NSMakeRect(0,0,260,80)];
    [window.contentView addSubview:web];
    [web loadHTMLString:@"<meta name='color-scheme' content='light dark'><input type=checkbox switch id=s><input type=checkbox switch id=d disabled>" baseURL:nil];
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:10];
    while (web.loading && deadline.timeIntervalSinceNow > 0)
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
    for (NSString *name in @[NSAppearanceNameAqua,NSAppearanceNameDarkAqua]) {
        web.appearance = [NSAppearance appearanceNamed:name];
        __block NSDictionary *result;
        [web evaluateJavaScript:@"(() => { s.focus(); d.click(); return {native:s.switch===true, width:s.offsetWidth,height:s.offsetHeight, focused:document.activeElement===s, disabled:d.disabled&&!d.checked,aligned:s.offsetTop===d.offsetTop} })()"
              completionHandler:^(id value,NSError *error){assert(!error);result = value;}];
        while (!result && deadline.timeIntervalSinceNow > 0)
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
        NSLog(@"WebKit %@ %@",name,result);
        assert([result[@"disabled"] boolValue] && [result[@"aligned"] boolValue] && [result[@"focused"] boolValue]);
        if (@available(macOS 14.4,*)) {
            assert([result[@"native"] boolValue] && [result[@"width"] doubleValue] > [result[@"height"] doubleValue]);
        }
    }
    [web removeFromSuperview];
}

static void pumpUntil(BOOL (^ready)(void)) {
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:5];
    while (!ready() && deadline.timeIntervalSinceNow>0)
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.04]];
    assert(ready());
}
static BOOL webSheet(WKWebView *web, NSString *token, NSString *operation) {
    NSDictionary *args = @{@"token":token,@"operation":operation,@"width":@720,@"height":@420,@"title":@"任务工具"};
    NSData *data=[NSJSONSerialization dataWithJSONObject:args options:0 error:nil];
    return ops_web_sheet((__bridge void *)web,[[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding].UTF8String);
}
static void checkWebSheet(NSWindow *w) {
    WKWebView *web=[[WKWebView alloc] initWithFrame:w.contentView.bounds];
    [w.contentView addSubview:web];
    NSString *a = NSUUID.UUID.UUIDString, *b = NSUUID.UUID.UUIDString;
    NSString *page=[NSString stringWithFormat:@"<!doctype html><script>for(const id of ['%@','%@'])addEventListener('ops-sheet-open-'+id,e=>{e.preventDefault();const p=e.detail;window[id]=p;p.document.body.innerHTML='<input value=untouched>';});</script>",a,b];
    [web loadHTMLString:page baseURL:[NSURL URLWithString:@"https://example.invalid/"]];
    pumpUntil(^BOOL{return !web.loading;});
    id<WKUIDelegate> original=web.UIDelegate;
    assert(!webSheet(web,@"bad",@"open"));
    assert(webSheet(web,a,@"open"));
    pumpUntil(^BOOL{return web.UIDelegate==original;});
    assert(webSheet(web,a,@"present"));
    NSWindow *parent = w.attachedSheet;
    assert([parent isKindOfClass:NSPanel.class] && [parent.contentView isKindOfClass:WKWebView.class]);
    assert(opsDialogControls(w).window==parent && NSWidth(parent.contentView.frame)==720);
    assert(webSheet(web,a,@"resize"));
    assert(webSheet(web,b,@"open"));
    pumpUntil(^BOOL{return web.UIDelegate==original;});
    assert(webSheet(web,b,@"present"));
    assert(opsDialogControls(parent).window==parent.attachedSheet && parent.attachedSheet);
    assert(webSheet(web,b,@"close"));
    pumpUntil(^BOOL{return !parent.attachedSheet;});
    __block BOOL intact = NO;
    [web evaluateJavaScript:[NSString stringWithFormat:@"window['%@'].document.querySelector('input').value",a]
        completionHandler:^(id value,NSError *error){intact=[value isEqual:@"untouched"];}];
    pumpUntil(^BOOL{return intact;});
    assert(webSheet(web,a,@"close"));
    // A follow-up dialog can be opened in the same event as the dismissal.
    assert(webSheet(web,b,@"open"));
    pumpUntil(^BOOL{return web.UIDelegate==original;});
    assert(webSheet(web,b,@"present"));
    pumpUntil(^BOOL{return [w.attachedSheet.identifier isEqual:b];});
    assert(webSheet(web,b,@"close"));
    pumpUntil(^BOOL{return w.attachedSheet==nil && ![objc_getAssociatedObject(web,&sheetOwnersKey) count];});
    [web removeFromSuperview];
}
int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
    [NSApp finishLaunching];
    events = [NSMutableArray new];
    sendAction = record;
    shell = [OpsShell new];
    shell.recent = [NSMutableArray array];
    shell.surfaces = [NSMutableDictionary dictionary];
    shell.segmentControls = [NSMutableDictionary dictionary];
    shell.segmentHosts = [NSMutableDictionary dictionary];
    NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,980,620)
       styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskResizable | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable
       backing:NSBackingStoreBuffered defer:NO];
    shell.window = w;
    shell.appMenu = [NSMenu new];
    [shell prepareWindow];
    OpsDelegateProbe *probe = [OpsDelegateProbe new];
    assert(opsRegisterDock(probe) && opsRegisterDock(probe));
    assert(([shell update:@{@"kind":@"state",@"edited":@YES,@"language":@"zh-CN"}] && w.documentEdited));
    NSMenu *dock = [probe applicationDockMenu:NSApp];
    assert(dock.numberOfItems == 3);
    [dock performActionForItemAtIndex:0];
    assert([events.lastObject isEqual:@"ssh"]);
    CGFloat initialHeight = NSHeight(w.frame);
    for (NSString *theme in @[@"light",@"dark",@"system"]) {
      for (NSNumber *mode in @[@YES,@NO]) {
        NSDictionary *state = @{@"kind":@"state",@"theme":theme,@"work":mode,@"glass":mode,@"language":@"zh-CN",@"languages":@[@[@"zh-CN",@"中文"],@[@"en",@"English"]],@"keys":@[@",",@"w",@"n",@"[",@"]"],@"hasPanel":mode,@"hasSide":@YES,@"sidebar":mode,@"notify":mode};
        assert(([shell update:state] && !w.documentEdited));
        assert([shell.appMenu itemWithTitle:mode.boolValue ? @"收起侧栏" : @"展开侧栏"]);
        assert([shell.appMenu itemWithTitle:@"任务通知"].state == mode.boolValue);
        assert(w.toolbar.allowsUserCustomization);
        assert([[shell.appMenu itemWithTitle:@"关闭当前标签"].keyEquivalent isEqual:@"w"]);
        assert(([shell update:@{@"kind":@"caption",@"title":@"OPS",@"subtitle":@"test"}]));
        assert([w.title isEqual:@"OPS"]);
        assert(w.titleVisibility == NSWindowTitleHidden);
        if (@available(macOS 11,*)) assert([w.subtitle isEqual:@"test"]);
        assert((w.toolbar && [w standardWindowButton:NSWindowCloseButton]));
        NSArray *expected = mode.boolValue
          ? @[@"mode", NSToolbarFlexibleSpaceItemIdentifier, @"theme", NSToolbarSpaceItemIdentifier,
              @"language", NSToolbarSpaceItemIdentifier, @"search", @"pin", @"panel", @"history"]
          : @[@"mode", NSToolbarFlexibleSpaceItemIdentifier, @"theme", NSToolbarSpaceItemIdentifier,
              @"language", NSToolbarSpaceItemIdentifier, @"search", @"pin", @"ssh"];
        assert([[w.toolbar.items valueForKey:@"itemIdentifier"] isEqual:expected]);
        [w.contentView.superview layoutSubtreeIfNeeded];
        NSView *modeView = w.toolbar.items.firstObject.view;
        assert(NSMinX([modeView convertRect:modeView.bounds toView:nil]) < 130);
        NSView *search = w.toolbar.items[6].view;
        NSToolbar *originalBar = w.toolbar;
        NSSegmentedControl *modeSwitch = (id)modeView;
        modeSwitch.selectedSegment = mode.boolValue ? 1 : 0;
        [modeSwitch sendAction:modeSwitch.action to:modeSwitch.target];
        assert([events.lastObject isEqual:mode.boolValue ? @"ops" : @"work"]);
        assert(![[shell toolbarAllowedItemIdentifiers:w.toolbar] containsObject:@"sidebar"]);
        assert(![shell toolbar:w.toolbar itemForItemIdentifier:@"sidebar" willBeInsertedIntoToolbar:YES]);
        for (NSNumber *shown in @[@YES,@NO]) {
            NSMutableDictionary *changed = [state mutableCopy];
            changed[@"sidebar"] = shown;
            assert([shell update:changed]);
            assert(w.toolbar == originalBar && search == w.toolbar.items[6].view);
            NSMenuItem *side = [shell.appMenu itemWithTitle:shown.boolValue ? @"收起侧栏" : @"展开侧栏"];
            [shell.appMenu performActionForItemAtIndex:[shell.appMenu indexOfItem:side]];
            assert([events.lastObject isEqual:@"sidebar"]);
        }
        assert(NSMinX([search convertRect:search.bounds toView:nil]) > NSWidth(w.frame) / 2);
        assert(NSHeight(w.frame) <= initialHeight);
        for (NSToolbarItem *item in w.toolbar.items) {
          if ([item.itemIdentifier isEqual:@"theme"] || [item.itemIdentifier isEqual:@"language"]) {
            assert([item isKindOfClass:NSMenuToolbarItem.class]);
            NSMenuToolbarItem *dropdown = (NSMenuToolbarItem *)item;
            assert(dropdown.menu.numberOfItems >= 2 && dropdown.showsIndicator);
            assert(dropdown.menu.itemArray.firstObject.state == ([item.itemIdentifier isEqual:@"language"] || [theme isEqual:@"system"]));
          }
        }
        assert(([shell update:@{@"kind":@"frames",@"frames":@{@"tasks":@[@52,@0,@220,@480]}}]));
        assert((shell.surfaces.count==(shell.glass ? 1 : 0)));
        NSArray *buttons=@[@{@"symbol":@"house",@"fallback":@"house",@"label":@"Home",@"x":@26,@"y":@30,@"active":@YES},
          @{@"symbol":@"terminal",@"fallback":@"terminal",@"label":@"Terminal",@"x":@26,@"y":@72}];
        assert(([shell update:@{@"kind":@"rail",@"items":buttons}]));
        assert((shell.rail.pictures.count==2 && ![shell.rail hitTest:NSMakePoint(26,30)]));
        NSMutableDictionary *home = [buttons[0] mutableCopy];
        NSMutableDictionary *terminal = [buttons[1] mutableCopy];
        terminal[@"hover"] = @YES;
        terminal[@"pressed"] = @YES;
        assert(([shell update:@{@"kind":@"rail",@"items":@[home,terminal]}]));
        assert([shell.rail.pictures[@"terminal"].contentTintColor isEqual:NSColor.labelColor]);
        NSImageView *pressed = shell.rail.pictures[@"terminal"];
        assert(pressed.imageAlignment == NSImageAlignCenter);
        assert(NSMidX(pressed.frame)==26 && NSMidY(pressed.frame)==72);
        home[@"dimmed"] = @YES;
        assert(([shell update:@{@"kind":@"rail",@"items":@[home,buttons[1]]}]));
        assert([pressed.contentTintColor isEqual:NSColor.secondaryLabelColor]);
        assert(shell.rail.pictures[@"house"].alphaValue < 0.5 && !shell.rail.selection.hidden);
        home[@"obscured"] = @YES;
        assert(([shell update:@{@"kind":@"rail",@"items":@[home,buttons[1]]}]));
        assert(shell.rail.pictures[@"house"].hidden && shell.rail.selection.hidden && !shell.rail.pictures[@"terminal"].hidden);
        assert(([shell update:@{@"kind":@"rail",@"items":buttons}]));
        assert(!shell.rail.pictures[@"house"].hidden && shell.rail.pictures[@"house"].alphaValue == 1);
        NSLog(@"%@ %@ toolbar=%ld, highlight=%@ %@, web height=%.0f",theme,mode,w.toolbar.items.count,shell.rail.selection.class, shell.rail.pictures[@"house"].image.name,NSHeight(w.contentView.bounds));
      }
    }
    [w.toolbar removeItemAtIndex:6];
    [shell updateToolbar];
    assert(![[w.toolbar.items valueForKey:@"itemIdentifier"] containsObject:@"search"]);
    NSResponder *responder = w.firstResponder;
    NSDictionary *selectionData = @{@"kind":@"selection", @"token":@"first", @"x":@950, @"top":@10,
      @"bottom":@40, @"left":@40, @"right":@920, @"locked":@YES,
      @"labels":@{@"copy":@"复制", @"quote":@"添加到对话", @"open":@"在右侧打开"}};
    assert([shell update:selectionData]);
    assert(shell.selection.numberOfItems == 3 && ![shell.selection itemAtIndex:1].enabled);
    assert(w.firstResponder == responder && [shell.selection itemAtIndex:0].enabled);
    assert([[shell.selection itemAtIndex:0].keyEquivalent isEqual:@"c"]);
    assert(([shell update:@{@"kind":@"hideSelection",@"token":@"stale"}]));
    assert([shell.selection.token isEqual:@"first"]);
    [shell.selection performActionForItemAtIndex:0];
    assert([events.lastObject isEqual:@"selection:first:copy"]);
    assert([shell update:selectionData]);
    assert(([shell update:@{@"kind":@"hideSelection",@"token":@"first"}]));
    assert(!shell.selection);
    NSMenu *menu=[shell popupItems:@[@{@"title":@"Open",@"id":@"one",@"disabled":@YES}]];
    assert((!menu.itemArray.firstObject.enabled));
    NSDictionary *segments = @{@"kind":@"segments", @"token":@"test", @"label":@"终端内容",
        @"labels":@[@"输出", @"终端"], @"selected":@0, @"width":@132, @"height":@36, @"x":@700, @"y":@80};
    assert([shell update:segments]);
    NSSegmentedControl *control = shell.segmentControls[@"test"];
    assert([control isKindOfClass:NSSegmentedControl.class] && [control isDescendantOf:w.contentView]);
    assert([control isDescendantOf:(shell.segmentHosts[@"test"] ?: w.contentView)]);
    assert(control.segmentCount == 2 && control.selectedSegment == 0 && control.frame.size.height > 0);
    NSSegmentedControl *modeControl = (id)w.toolbar.items.firstObject.view;
    assert([modeControl isKindOfClass:NSSegmentedControl.class]);
    assert(control.segmentStyle == modeControl.segmentStyle && control.action == modeControl.action);
    assert(control.target == modeControl.target && control.trackingMode == modeControl.trackingMode);
    NSSegmentedControl *standard = [NSSegmentedControl segmentedControlWithLabels:segments[@"labels"]
        trackingMode:NSSegmentSwitchTrackingSelectOne target:nil action:nil];
    assert(control.segmentStyle == standard.segmentStyle);
    assert(control.selectedSegmentBezelColor == standard.selectedSegmentBezelColor ||
        [control.selectedSegmentBezelColor isEqual:standard.selectedSegmentBezelColor]);
    assert(NSWidth(control.frame) < 132 && NSMinX([control convertRect:control.bounds toView:w.contentView]) == 700);
    NSMutableDictionary *english = [segments mutableCopy];
    english[@"width"] = @180;
    english[@"labels"] = @[@"Output", @"Terminal"];
    assert([shell update:english] && shell.segmentControls[@"test"] == control);
    assert([[control labelForSegment:1] isEqual:@"Terminal"] && NSWidth(control.frame) <= 180);
    assert([shell update:segments]);
    control.selectedSegment = 1;
    [control sendAction:control.action to:control.target];
    assert([events.lastObject isEqual:@"segment:test:1"]);
    assert([shell update:segments] && shell.segmentControls[@"test"] == control && control.selectedSegment == 0);
    NSMutableDictionary *filters = [segments mutableCopy];
    filters[@"token"] = @"status";
    filters[@"labels"] = @[@"全部", @"运行中", @"等待中", @"中断", @"已成功", @"失败", @"已取消"];
    filters[@"disabled"] = @[@NO,@YES];
    filters[@"selected"] = @6;
    filters[@"width"] = @110;
    assert([shell update:filters]);
    NSSegmentedControl *status = shell.segmentControls[@"status"];
    assert(status.segmentCount == 7 && ![status isEnabledForSegment:1]);
    assert(status.enclosingScrollView && status.enclosingScrollView.contentView.bounds.origin.x > 0);
    assert(status.controlSize == control.controlSize && control.superview);
    [status sendAction:status.action to:status.target];
    assert([events.lastObject isEqual:@"segment:status:6"]);
    filters[@"width"] = @690;
    assert([shell update:filters] && [status isDescendantOf:(shell.segmentHosts[@"status"] ?: w.contentView)] && !status.enclosingScrollView);
    filters[@"labels"] = @[@"全部"];
    filters[@"selected"] = @(-1);
    assert([shell update:filters] && status.segmentCount == 1 && status.selectedSegment == -1);
    assert(![shell update:@{@"kind":@"segments"}] && !control.superview);
    shell.glass = YES;
    assert([shell update:segments]);
    assert([shell.segmentControls[@"test"] isDescendantOf:w.contentView]);
    assert([shell.segmentControls[@"test"] isDescendantOf:(shell.segmentHosts[@"test"] ?: w.contentView)]);
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
    if (@available(macOS 26,*)) {
        if (hasNativeGlass(YES)) {
            NSGlassEffectView *material = (id)shell.segmentHosts[@"test"];
            assert([material isKindOfClass:NSGlassEffectView.class]);
            assert(material.contentView == shell.segmentControls[@"test"] && material.superview == w.contentView);
        }
    }
#endif
    shell.glass = NO;
    assert([shell update:segments] && !shell.segmentHosts.count);
    assert(shell.segmentControls[@"test"].superview == w.contentView);
    shell.glass = YES;
    assert([shell update:segments]);
    assert(![shell update:@{@"kind":@"segments"}] && !shell.segmentControls.count && !shell.segmentHosts.count);
    NSMenu *taskMenu = [shell popupItems:@[
        @{@"title":@"输出偏好", @"id":@"task:1", @"children":@[
            @{@"title":@"自动", @"id":@"task:2", @"checked":@YES}
        ]},
        @{@"separator":@YES},
        @{@"title":@"删除对话", @"id":@"task:3", @"danger":@YES}
    ]];
    NSMenu *outputMenu = taskMenu.itemArray.firstObject.submenu;
    assert(outputMenu.itemArray.firstObject.state == NSControlStateValueOn);
    assert(taskMenu.itemArray[1].separatorItem && [taskMenu.itemArray.lastObject.title isEqual:@"删除对话"]);
    [outputMenu performActionForItemAtIndex:0];
    assert([events.lastObject isEqual:@"context:task:2"]);
    assert(([shell update:@{@"kind":@"search",@"token":@"test",@"rows":@[@{@"id":@"settings",@"title":@"设置",@"category":@"OPS",@"match":@"设置"}]}]));
    assert((shell.table.numberOfRows==1 && shell.table.selectedRow==0));
    [shell.panel.contentView layoutSubtreeIfNeeded];
    OpsSearchCell *title = [shell.table viewAtColumn:0 row:0 makeIfNecessary:YES];
    [title layoutSubtreeIfNeeded];
    assert(NSMinX(title.textField.frame) > NSMaxX(title.imageView.frame));
    assert(fabs(NSMidY(title.textField.frame)-NSMidY(title.bounds)) <= 1);
    assert(shell.field.bordered || shell.field.bezeled);
    assert(shell.emptyLabel.hidden && shell.countLabel.stringValue.length);
    shell.field.stringValue = @"absent";
    [shell filter];
    assert(!shell.emptyLabel.hidden && !shell.table.numberOfRows);
    shell.field.stringValue = @"";
    [shell filter];
    assert(([shell control:shell.field textView:[NSTextView new] doCommandBySelector:@selector(cancelOperation:)]));
    assert((!shell.panel && [events.lastObject isEqual:@"dismiss:test"]));
    assert((![shell previewData:@{@"ext":@"pem",@"bytes":@""}]));
    NSArray *rows = @[
      @{@"id":@"one",@"title":@"A",@"category":@"OPS",@"match":@"a"},
      @{@"id":@"two",@"title":@"B",@"category":@"OPS",@"match":@"b"}
    ];
    assert(([shell update:@{@"kind":@"search",@"token":@"test",@"rows":rows}]));
    assert(!shell.table.acceptsFirstResponder);
    assert(!shell.table.action && shell.table.doubleAction == @selector(openRow:));
    NSTextView *editor = [NSTextView new];
    [editor setMarkedText:@"zhong" selectedRange:NSMakeRange(5,0) replacementRange:NSMakeRange(NSNotFound,0)];
    assert(editor.hasMarkedText);
    for (NSString *command in @[@"moveDown:",@"moveUp:",@"cancelOperation:",@"insertNewline:"])
        assert(![shell control:shell.field textView:editor doCommandBySelector:NSSelectorFromString(command)]);
    [editor unmarkText];
    shell.field.stringValue = @"a";
    [shell controlTextDidChange:[NSNotification notificationWithName:NSControlTextDidChangeNotification object:shell.field]];
    shell.field.stringValue = @"b";
    [shell controlTextDidChange:[NSNotification notificationWithName:NSControlTextDidChangeNotification object:shell.field]];
    assert(shell.results.count == 2 && shell.table.numberOfRows == 2);
    assert(([shell update:@{@"kind":@"results",@"token":@"test",@"query":@"a",@"revision":@1,@"rows":@[]}]));
    assert(shell.results.count == 2);
    assert(([shell update:@{@"kind":@"results",@"token":@"test",@"query":@"b",@"revision":@2,@"rows":rows}]));
    assert(shell.results.count==1 && [shell.results[0][@"id"] isEqual:@"two"]);
    shell.field.stringValue = @"";
    [shell controlTextDidChange:[NSNotification notificationWithName:NSControlTextDidChangeNotification object:shell.field]];
    assert(([shell update:@{@"kind":@"results",@"token":@"test",@"query":@"",@"revision":@3,@"rows":rows}]));
    [shell.recent addObject:@"two"];
    [shell filter];
    assert([shell.results[0][@"id"] isEqual:@"two"]);
    assert([shell control:shell.field textView:editor doCommandBySelector:@selector(moveDown:)]);
    assert(shell.table.selectedRow == 1);
    assert([shell control:shell.field textView:editor doCommandBySelector:@selector(moveUp:)]);
    assert(shell.table.selectedRow == 0);
    NSString *selection = [@"pick:test:" stringByAppendingString:shell.results[0][@"id"]];
    assert([shell control:shell.field textView:editor doCommandBySelector:@selector(insertNewline:)]);
    assert(!shell.panel && [events containsObject:selection]);
    assert(([shell previewData:@{@"ext":@"txt",@"name":@"Test.txt",@"bytes":@"T1BT"}]));
    NSURL *cache = shell.cache;
    assert([NSFileManager.defaultManager fileExistsAtPath:cache.path]);
    [shell.preview close];
    assert(![NSFileManager.defaultManager fileExistsAtPath:cache.path]);
    for (NSString *key in @[@"folder",@"ext:txt",@"generic"]) {
        NSData *png = [[NSData alloc] initWithBase64EncodedString:opsTypeIcon(key) options:0];
        NSImage *image = [[NSImage alloc] initWithData:png];
        assert(image && image.size.width == 36 && image.size.height == 36);
    }
    assert(([shell update:@{@"kind":@"typeIcons",@"keys":@[@"folder",@"ext:txt"],@"token":@"icons"}]));
    assert([events.lastObject hasPrefix:@"reply:icons:"]);
    assert(([shell update:@{@"kind":@"transferProgress",@"progress":@0.45,@"label":@"test"}]));
    assert(shell.progress && !shell.progress.indeterminate && shell.progress.doubleValue == 0.45);
    assert(([shell update:@{@"kind":@"transferProgress",@"progress":@0,@"unknown":@YES,@"label":@"test"}]));
    assert(shell.progress.indeterminate);
    assert(([shell update:@{@"kind":@"transferProgress",@"progress":@(-1)}]));
    assert(!shell.progress);
    NSDictionary *values = @{@"shortcuts":@[@"10 minutes",@"30 minutes",@"1 hour"],@"locale":@"en-US",
        @"value":@1893456000000,@"title":@"When",@"hint":@"Local time",@"confirm":@"OK",@"cancel":@"Cancel",
        @"kind":@"dateInput",@"token":@"date"};
    OpsDateInput *date = [[OpsDateInput alloc] initWithData:values];
    assert(date.picker.font.pointSize >= 20 && date.frame.size.height > 300);
    [date layoutSubtreeIfNeeded];
    NSView *host = date.calendar.superview;
    NSRect grid = [date.calendar convertRect:date.calendar.bounds toView:date];
    assert(NSWidth(grid) >= 1.7 * NSWidth(date.calendar.bounds));
    NSPoint center = [date convertPoint:NSMakePoint(NSMidX(grid), NSMidY(grid)) toView:host.superview];
    NSView *hit = [host hitTest:center];
    assert(hit == date.calendar || [hit isDescendantOf:date.calendar]);
    assert(date.picker.dateValue.timeIntervalSince1970 == 1893456000);
    date.calendar.dateValue = [date.picker.dateValue dateByAddingTimeInterval:86400];
    [date sync:date.calendar];
    assert(date.picker.dateValue.timeIntervalSince1970 == 1893542400);
    assert([shell update:values]);
    assert(w.attachedSheet && ![shell update:values]);
    assert([shell update:filters] && [shell update:segments]);
    assert(shell.segmentControls.count == 2);
    [w endSheet:w.attachedSheet returnCode:NSAlertFirstButtonReturn];
    [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.4]];
    assert([events containsObject:@"reply:date:ok:1893456000000"]);
    assert(([shell update:@{@"kind":@"nameInput",@"title":@"Name",@"hint":@"File name",
        @"confirm":@"OK",@"cancel":@"Cancel",@"value":@"新建:文件.txt",@"token":@"name"}]));
    assert(w.attachedSheet);
    [w endSheet:w.attachedSheet returnCode:NSAlertFirstButtonReturn];
    [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.4]];
    assert([events containsObject:@"reply:name:ok:新建:文件.txt"]);
    [w orderFront:nil];
    NSResponder *previous = w.firstResponder;
    assert(([shell update:@{@"kind":@"toast",@"title":@"已复制",@"copy":@YES}]));
    assert([shell.banner isKindOfClass:NSPopover.class] && shell.banner.shown);
    NSTextField *feedback = (id)shell.banner.contentViewController.view.subviews.firstObject;
    assert(feedback.maximumNumberOfLines == 1 && feedback.alignment == NSTextAlignmentCenter);
    assert(NSWidth(feedback.frame) >= feedback.intrinsicContentSize.width);
    assert(shell.banner.contentSize.width < 140 && shell.banner.contentSize.height < 42);
    assert(w.firstResponder == previous);
    [shell.bannerTimer fire];
    assert(!shell.banner && !shell.bannerTimer);
    assert(([shell update:@{@"kind":@"toast",@"title":@"Copied",@"copy":@YES}]));
    feedback = (id)shell.banner.contentViewController.view.subviews.firstObject;
    assert(feedback.maximumNumberOfLines == 1 && NSWidth(feedback.frame) >= feedback.intrinsicContentSize.width);
    assert(([shell update:@{@"kind":@"toast",@"title":@"Details",@"body":@"A longer message with details"}]));
    assert(shell.banner.contentSize.height > 42);
    [shell closeBanner];
    assert(([shell update:@{@"kind":@"picker",@"token":@"pick",@"x":@100,@"y":@110,@"width":@60,@"height":@32,
        @"search":@"Search",@"empty":@"None", @"rows":@[@{@"id":@"0",@"label":@"First",@"match":@"First"},
        @{@"id":@"1",@"label":@"Second",@"match":@"Second 第二"}],@"buttons":@[@{@"id":@"all",@"label":@"All"}]}]));
    OpsPicker *vc = (id)shell.picker.contentViewController;
    assert([vc.table isKindOfClass:NSTableView.class] && vc.table.numberOfRows == 2);
    assert(NSWidth(vc.view.frame) > 325 && NSHeight(vc.view.frame) > 120);
    vc.field.stringValue = @"第二";
    [vc controlTextDidChange:[NSNotification notificationWithName:NSControlTextDidChangeNotification object:vc.field]];
    assert(vc.table.numberOfRows == 1 && vc.table.selectedRow == 0);
    [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.4]];
    [vc chooseRow:nil];
    [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.4]];
    assert([events containsObject:@"reply:pick:1"]);
    assert(([shell update:@{@"kind":@"picker",@"token":@"meter",@"x":@220,@"y":@250,@"width":@24,@"height":@24,
        @"lines":@[@"Budget"],@"percent":@26,@"modes":@[@"A",@"B",@"C"],@"mode":@1,@"scope":@"Scope"}]));
    OpsPicker *usage = (id)shell.picker.contentViewController;
    assert([usage.view.subviews.lastObject isKindOfClass:NSSegmentedControl.class]);
    [shell.picker close];
    [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.4]];
    assert([events containsObject:@"reply:meter:cancel"]);
    NSUInteger accessories = w.titlebarAccessoryViewControllers.count;
    assert(([shell update:@{@"kind":@"findStart",@"token":@"testFind"}]));
    assert(w.titlebarAccessoryViewControllers.count == accessories+1);
    shell.find.search.stringValue = @"test";
    [shell.find request:0];
    assert([events containsObject:@"findQuery:testFind:1:0:test"]);
    [shell.find result:@{@"token":@"testFind",@"revision":@1,@"index":@1,@"total":@3}];
    assert([shell.find.counter.stringValue isEqual:@"1 / 3"]);
    [shell.find closeFind];
    assert(w.titlebarAccessoryViewControllers.count == accessories);
    assert(([shell update:@{@"kind":@"preferences"}]));
    OpsPreferences *preferences = shell.preferences;
    assert(preferences.window != w && preferences.window.toolbar.items.count == 5);
    for (NSString *page in @[@"settings",@"permissions",@"memory",@"mcp",@"terminal"]) {
        [preferences display:page];
        assert([preferences.window.toolbar.selectedItemIdentifier isEqual:page]);
        NSScrollView *scroll = (id)preferences.window.contentView;
        assert([scroll.documentView isKindOfClass:NSStackView.class] && scroll.documentView.subviews.count > 1);
    }
    [preferences.window orderOut:nil];
    assert(([shell update:@{@"kind":@"search",@"global":@YES,@"token":@"global",@"rows":@[]}]));
    assert((shell.panel.styleMask & NSWindowStyleMaskNonactivatingPanel) && !shell.panel.parentWindow);
    [shell closeSearch];
    shell.overview = [NSTextView new];
    shell.assistant = [NSPopover new];
    shell.monitor = @{@"time":@(NSDate.date.timeIntervalSince1970),@"rows":@[@"test"]};
    [shell refreshAssistant];
    assert([shell.overview.string isEqual:@"test"]);
    shell.paused = YES;
    [shell refreshAssistant];
    assert(![shell.overview.string isEqual:@"test"]);
    checkSwitch(w);
    checkWebSheet(w);
    [w orderOut:nil];
    NSLog(@"AppKit checks complete");
  }
}
