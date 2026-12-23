// Local operation feedback stays inside the app. Task notifications have a
// separate UNUserNotificationCenter delivery path in System.h.
- (void)closeBanner {
    [_bannerTimer invalidate];
    _bannerTimer = nil;
    [_banner close];
    _banner = nil;
}

- (BOOL)showToast:(NSDictionary *)data {
    NSView *anchor = _window.contentView;
    NSString *title = data[@"title"], *body = data[@"body"];
    if (!title.length || !_window.visible || !anchor || _window.attachedSheet) return NO;
    NSString *text = body.length ? [NSString stringWithFormat:@"%@\n%@", title, body] : title;
    NSTextField *label = [NSTextField wrappingLabelWithString:text];
    CGFloat width = MIN(NSWidth(anchor.bounds) / 2, label.intrinsicContentSize.width);
    if (width <= 0) return NO;
    NSSize size = [label sizeThatFits:NSMakeSize(ceil(width), CGFLOAT_MAX)];
    if (size.height > NSHeight(anchor.bounds) / 3) return NO;
    NSViewController *controller = [NSViewController new];
    NSView *content = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, ceil(width)+24, ceil(size.height)+16)];
    label.frame = NSInsetRect(content.bounds, 12, 8);
    [content addSubview:label];
    controller.view = content;

    [self closeBanner];
    NSPopover *popover = [NSPopover new];
    popover.contentViewController = controller;
    popover.behavior = NSPopoverBehaviorTransient;
    popover.animates = !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    CGFloat y = anchor.flipped ? NSMinY(anchor.bounds) : NSMaxY(anchor.bounds)-1;
    [popover showRelativeToRect:NSMakeRect(NSMidX(anchor.bounds), y, 1, 1)
                         ofView:anchor preferredEdge:anchor.flipped ? NSMaxYEdge : NSMinYEdge];
    if (!popover.shown) return NO;
    _banner = popover;
    if ([data[@"copy"] boolValue] && NSApp.active && !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion)
        [NSHapticFeedbackManager.defaultPerformer performFeedbackPattern:NSHapticFeedbackPatternGeneric
            performanceTime:NSHapticFeedbackPerformanceTimeNow];
    NSAccessibilityPostNotificationWithUserInfo(_window, NSAccessibilityAnnouncementRequestedNotification,
        @{NSAccessibilityAnnouncementKey:text, NSAccessibilityPriorityKey:@(NSAccessibilityPriorityLow)});
    __weak OpsShell *owner = self;
    _bannerTimer = [NSTimer scheduledTimerWithTimeInterval:([data[@"copy"] boolValue] || [data[@"brief"] boolValue]) ? 1.5 : 3.2
        repeats:NO block:^(NSTimer *timer) {
            if (owner.bannerTimer == timer) [owner closeBanner];
        }];
    return YES;
}
