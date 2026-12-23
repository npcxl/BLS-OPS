// Included in OpsShell. One transient menu-bar panel, no second collection loop.
- (void)refreshAssistant {
    if (!_assistant || !_overview) return;
    BOOL stale = ![_monitor[@"rows"] count] ||
        NSDate.date.timeIntervalSince1970 - [_monitor[@"time"] doubleValue] > 30;
    NSString *text = [_monitor[@"rows"] componentsJoinedByString:@"\n"];
    if (stale) text = _zh ? @"暂无数据或数据已过期" : @"No data or stale";
    if (_paused) text = self.zh ? @"菜单栏更新已暂停" : @"Menu updates paused";
    [self refreshReview];
    if (_reviews.selectedItem.representedObject) return;
    if (![_overview.string isEqual:text]) {
        NSPoint offset = _overview.enclosingScrollView.contentView.bounds.origin;
        _overview.string = text;
        [_overview scrollPoint:offset];
    }
}
- (void)toggleAssistant:(id)sender {
    if (_assistant.shown) { [_assistant close]; return; }
    if (!_status.button.window) return;
    NSViewController *vc = [NSViewController new];
    NSStackView *stack = [NSStackView new];
    stack.orientation = NSUserInterfaceLayoutOrientationVertical;
    stack.spacing = 8;
    stack.edgeInsets = NSEdgeInsetsMake(12,12,12,12);
    NSScrollView *scroll = [NSTextView scrollableTextView];
    scroll.drawsBackground = NO;
    scroll.borderType = NSNoBorder;
    _overview = scroll.documentView;
    _overview.drawsBackground = NO;
    _overview.backgroundColor = NSColor.clearColor;
    _overview.editable = NO;
    _overview.richText = NO;
    [_overview setAccessibilityLabel:_zh?@"运行概览":@"System overview"];
    [stack addArrangedSubview:scroll];
    [scroll.widthAnchor constraintEqualToConstant:430].active = YES;
    [scroll.heightAnchor constraintEqualToConstant:298].active = YES;
    _reviews = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
    _reviews.target = self;
    _reviews.action = @selector(selectReview:);
    [_reviews.widthAnchor constraintEqualToConstant:420].active = YES;
    [stack addArrangedSubview:_reviews];
    _grant = [NSButton buttonWithTitle:_zh?@"验证并允许本次":@"Verify and Allow Once" target:self action:@selector(review:)];
    _reject = [NSButton buttonWithTitle:_zh?@"验证并拒绝":@"Verify and Deny" target:self action:@selector(review:)];
    [stack addArrangedSubview:[NSStackView stackViewWithViews:@[_reject,_grant]]];
    for (NSArray *row in @[@[@"show",@"chat",@"ssh"], @[@"monitor",@"security",@"automations"], @[@"pause",@"quit"]]) {
        NSStackView *group = [NSStackView new];
        for (NSString *key in row) {
            NSButton *b = [NSButton buttonWithTitle:self.labels[key] target:self action:@selector(assistantAction:)];
            b.identifier = key;
            [group addArrangedSubview:b];
        }
        [stack addArrangedSubview:group];
    }
    stack.frame = (NSRect){NSZeroPoint,stack.fittingSize};
    vc.view = stack;
    _assistant = [NSPopover new];
    _assistant.contentViewController = vc;
    _assistant.behavior = NSPopoverBehaviorTransient;
    [self refreshAssistant];
    [_assistant showRelativeToRect:_status.button.bounds ofView:_status.button preferredEdge:NSMinYEdge];
}
- (void)assistantAction:(NSButton *)sender {
    if ([sender.identifier isEqual:@"pause"]) {
        _paused = !_paused;
        sender.title = self.labels[@"pause"];
        [self refreshAssistant];
        return;
    }
    [_assistant close];
    [self act:sender];
}
- (void)refreshReview {
    if (!_reviews) return;
    NSString *selection = _reviews.selectedItem.representedObject[@"token"];
    [_reviews removeAllItems];
    [_reviews addItemWithTitle:_zh?@"查看待审批操作…":@"Review pending operations…"];
    _reviews.enabled = !_paused && [_monitor[@"reviews"] count] > 0 &&
        NSDate.date.timeIntervalSince1970 - [_monitor[@"time"] doubleValue] < 30;
    if (_reviews.enabled) {
        for (NSDictionary *entry in _monitor[@"reviews"]) {
            NSString *title = [NSString stringWithFormat:@"%ld. %@",(long)_reviews.numberOfItems, entry[@"title"]];
            [_reviews addItemWithTitle:title];
            _reviews.lastItem.representedObject = entry;
            if ([selection isEqual:entry[@"token"]]) [_reviews selectItem:_reviews.lastItem];
        }
    }
    [self selectReview:nil];
}
- (void)selectReview:(id)sender {
    NSDictionary *entry = _reviews.selectedItem.representedObject;
    _grant.enabled = _reject.enabled = entry != nil && !_authorizing;
    if (entry) {
        NSString *level = [entry[@"danger"] boolValue] ? (_zh?@"高危操作":@"High risk") : (_zh?@"写入操作":@"Write");
        _overview.string = [NSString stringWithFormat:@"%@\n%@\n\n%@",level,entry[@"title"],entry[@"detail"]];
        [_overview scrollPoint:NSZeroPoint];
    } else if (sender) [self refreshAssistant];
}
- (void)review:(NSButton *)button {
    NSString *token = _reviews.selectedItem.representedObject[@"token"];
    if (!token || _authorizing || !button.enabled) return;
    BOOL allow = button == _grant;
    _authorizing = YES;
    _grant.enabled = _reject.enabled = NO;
    [_assistant close];
    verifyOwner(_zh, ^(BOOL ok) {
        self.authorizing = NO;
        if (ok) emitOps([NSString stringWithFormat:@"review:%@:%@",token,allow?@"allow":@"deny"]);
        else emitOps(@"authFailed");
    });
}
