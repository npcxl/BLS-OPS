// AppKit owns tracking, contrast, shortcuts and dismissal. The selected text
// stays in WKWebView. Only an opaque selection token and action return to it.
@interface OpsSelectionMenu : NSMenu
@property(copy) NSString *token;
+ (instancetype)showFor:(NSWindow *)window data:(NSDictionary *)data;
- (void)dismiss;
@end

@implementation OpsSelectionMenu
- (void)choose:(NSMenuItem *)item {
    if (!item.enabled || !_token) return;
    emitOps([NSString stringWithFormat:@"selection:%@:%@",_token,item.representedObject]);
    _token = nil;
}
- (void)dismiss {
    _token = nil;
    [self cancelTracking];
}
+ (instancetype)showFor:(NSWindow *)window data:(NSDictionary *)data {
    NSView *host = window.contentView;
    NSDictionary *labels = data[@"labels"];
    if (!host || window.attachedSheet || ![data[@"token"] length] ||
        ![labels[@"copy"] length] || ![labels[@"quote"] length]) return nil;
    OpsSelectionMenu *menu = [[self alloc] initWithTitle:@""];
    menu.token = data[@"token"];
    menu.autoenablesItems = NO;
    menu.minimumWidth = 172;
    NSDictionary *icons = @{@"copy":@"doc.on.doc", @"quote":@"quote.bubble", @"open":@"globe"};
    for (NSString *key in @[@"copy",@"quote",@"open"]) {
        if (![labels[key] length]) continue;
        NSMenuItem *item = [menu addItemWithTitle:labels[key] action:@selector(choose:)
            keyEquivalent:[key isEqual:@"copy"] ? @"c" : @""];
        item.target = menu;
        item.representedObject = key;
        item.image = symbol(icons[key],nil);
        item.enabled = ![key isEqual:@"quote"] || ![data[@"locked"] boolValue];
    }
    // Let the mouse-up finish and allow a subsequent click to cancel before
    // entering AppKit's tracking loop. Never block a pending hide IPC.
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 140 * NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        if (!menu.token || !window.isKeyWindow || window.attachedSheet || host.window != window) return;
        NSSize size = menu.size;
        CGFloat left = MAX(0,[data[@"left"] doubleValue])+6;
        CGFloat right = MIN(NSWidth(host.bounds),[data[@"right"] doubleValue])-6;
        CGFloat x = MAX(left,MIN([data[@"x"] doubleValue],right-size.width));
        CGFloat y = [data[@"top"] doubleValue]-size.height-8;
        if (y < 6) y = [data[@"bottom"] doubleValue]+8;
        y = MAX(6,MIN(y,NSHeight(host.bounds)-size.height-6));
        NSPoint point = NSMakePoint(round(x),round(host.flipped ? y : NSHeight(host.bounds)-y));
        [menu popUpMenuPositioningItem:nil atLocation:point inView:host];
        menu.token = nil;
    });
    return menu;
}
@end
