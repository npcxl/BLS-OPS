// The title bar reserves its own height even during full screen transitions.
@interface OpsFindBar : NSTitlebarAccessoryViewController <NSSearchFieldDelegate>
@property(strong) NSSearchField *search;
@property(strong) NSTextField *counter;
@property(strong) NSSegmentedControl *arrows;
@property(weak) NSResponder *previous;
@property(weak) NSWindow *host;
@property(copy) NSString *token;
@property NSUInteger revision;
@property BOOL zh;
@end
@implementation OpsFindBar
- (void)open:(NSWindow *)window data:(NSDictionary *)data chinese:(BOOL)zh {
    _zh = zh;
    _host = window;
    _token = data[@"token"];
    _previous = window.firstResponder;
    self.layoutAttribute = NSLayoutAttributeBottom;
    NSView *row = [[NSView alloc] initWithFrame:NSMakeRect(0,0,NSWidth(window.contentView.bounds),38)];
    row.autoresizingMask = NSViewWidthSizable;
    _search = [NSSearchField new];
    _search.placeholderString = zh ? @"页内查找" : @"Find in page";
    [_search setAccessibilityLabel:_search.placeholderString];
    _search.delegate = self;
    _counter = [NSTextField labelWithString:@"0 / 0"];
    _arrows = [NSSegmentedControl segmentedControlWithLabels:zh?@[@"上一个",@"下一个"]:@[@"Previous",@"Next"]
        trackingMode:NSSegmentSwitchTrackingMomentary target:self action:@selector(move:)];
    NSButton *done = [NSButton buttonWithTitle:zh?@"完成":@"Done" target:self action:@selector(closeFind)];
    NSStackView *stack = [NSStackView stackViewWithViews:@[_search,_counter,_arrows,done]];
    [row addSubview:stack];
    stack.translatesAutoresizingMaskIntoConstraints = NO;
    [stack.trailingAnchor constraintEqualToAnchor:row.trailingAnchor constant:-12].active = YES;
    [stack.centerYAnchor constraintEqualToAnchor:row.centerYAnchor].active = YES;
    [_search.widthAnchor constraintEqualToConstant:245].active = YES;
    self.view = row;
    [window addTitlebarAccessoryViewController:self];
    [window makeFirstResponder:_search];
    _arrows.enabled = NO;
}
- (void)closeFind {
    if (!_token) return;
    emitOps([@"findClose:" stringByAppendingString:_token]);
    _token = nil;
    [self removeFromParentViewController];
    if (_previous) [_host makeFirstResponder:_previous];
}
- (void)request:(NSInteger)delta {
    if (!_token) return;
    emitOps([NSString stringWithFormat:@"findQuery:%@:%lu:%ld:%@",_token,(unsigned long)++_revision,(long)delta,_search.stringValue]);
}
- (void)controlTextDidChange:(NSNotification *)notification {
    if (![(NSTextView *)_search.currentEditor hasMarkedText]) [self request:0];
}
- (void)move:(NSSegmentedControl *)sender { [self request:sender.selectedSegment == 0 ? -1 : 1]; }
- (BOOL)control:(NSControl *)control textView:(NSTextView *)text doCommandBySelector:(SEL)cmd {
    if (text.hasMarkedText) return NO;
    if (cmd == @selector(cancelOperation:)) { [self closeFind]; return YES; }
    if (cmd == @selector(insertNewline:)) { [self request:(NSApp.currentEvent.modifierFlags & NSEventModifierFlagShift) ? -1 : 1]; return YES; }
    return NO;
}
- (void)result:(NSDictionary *)data {
    if (![_token isEqual:data[@"token"]] || _revision != [data[@"revision"] unsignedIntegerValue]) return;
    _arrows.enabled = [data[@"total"] integerValue] > 0;
    _counter.stringValue = [NSString stringWithFormat:@"%@ / %@",data[@"index"],data[@"total"]];
}
@end
