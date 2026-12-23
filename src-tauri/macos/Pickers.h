// Anchors are used once, at presentation. No scrolling/geometry observers.
// Only presentation strings and opaque row indices cross the bridge.
@interface OpsPicker : NSViewController <NSPopoverDelegate,NSTableViewDelegate,NSTableViewDataSource,NSSearchFieldDelegate>
@property(weak) NSPopover *popover;
@property(copy) NSDictionary *data;
@property(copy) NSArray *visible;
@property(strong) NSTableView *table;
@property(strong) NSSearchField *field;
@property(strong) NSTextField *empty;
@property(copy) NSString *reply;
@end

@implementation OpsPicker
- (void)finish:(NSString *)value {
    if (!_data || _reply) return;
    _reply = value;
    [_popover close];
}
- (void)popoverWillClose:(NSNotification *)note {
    NSString *token = _data[@"token"];
    _data = nil;
    _visible = nil;
    if (token) emitOps([NSString stringWithFormat:@"reply:%@:%@",token,_reply ?: @"cancel"]);
}
- (void)action:(NSButton *)sender { [self finish:sender.identifier]; }
- (void)segment:(NSSegmentedControl *)control {
    if (control.selectedSegment >= 0)
        [self finish:[NSString stringWithFormat:@"%@:%ld",control.identifier,(long)control.selectedSegment]];
}
- (void)budget:(NSPopUpButton *)button {
    [self finish:[NSString stringWithFormat:@"budget:%ld",(long)button.indexOfSelectedItem]];
}
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table { return _visible.count; }
- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)col row:(NSInteger)row {
    NSDictionary *r = _visible[row];
    NSString *label = r[@"label"];
    if ([r[@"hint"] length]) label = [NSString stringWithFormat:@"%@ — %@",label,r[@"hint"]];
    NSTextField *cell = [NSTextField labelWithString:label];
    cell.lineBreakMode = NSLineBreakByTruncatingTail;
    cell.toolTip = label;
    return cell;
}
- (void)chooseRow:(id)sender {
    NSInteger i = sender ? _table.clickedRow : _table.selectedRow;
    if (i >= 0 && i < _visible.count) [self finish:_visible[i][@"id"]];
}
- (void)controlTextDidChange:(NSNotification *)note {
    NSString *query = [_field.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    NSMutableArray *matches = [NSMutableArray array];
    NSInteger selected = 0;
    for (NSDictionary *r in _data[@"rows"]) {
        if (query.length && ![r[@"match"] localizedStandardContainsString:query]) continue;
        if (!query.length && [r[@"checked"] boolValue]) selected = matches.count;
        [matches addObject:r];
    }
    _visible = matches;
    _empty.hidden = matches.count > 0;
    [_table reloadData];
    if (matches.count) {
        [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:selected] byExtendingSelection:NO];
        [_table scrollRowToVisible:selected];
    }
}
- (BOOL)control:(NSControl *)c textView:(NSTextView *)text doCommandBySelector:(SEL)command {
    if (text.hasMarkedText) return NO;
    if (command == @selector(insertNewline:)) { [self chooseRow:nil]; return YES; }
    if (command == @selector(cancelOperation:) && !_field.stringValue.length) { [_popover close]; return YES; }
    if (_visible.count && (command == @selector(moveDown:) || command == @selector(moveUp:))) {
        NSInteger count = _visible.count;
        NSInteger i = (_table.selectedRow + (command == @selector(moveDown:) ? 1 : -1) + count) % count;
        [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:i] byExtendingSelection:NO];
        [_table scrollRowToVisible:i];
        return YES;
    }
    return NO;
}
- (void)loadRows:(NSStackView *)stack {
    _field = [NSSearchField new];
    _field.placeholderString = _data[@"search"];
    [_field setAccessibilityLabel:_field.placeholderString];
    _field.delegate = self;
    [stack addArrangedSubview:_field];
    NSScrollView *scroll = [NSScrollView new];
    scroll.hasVerticalScroller = YES;
    _table = [NSTableView new];
    _table.headerView = nil;
    NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@"title"];
    column.width = 320;
    [_table addTableColumn:column];
    _table.columnAutoresizingStyle = NSTableViewUniformColumnAutoresizingStyle;
    _table.delegate = self;
    _table.dataSource = self;
    _table.target = self;
    _table.action = @selector(chooseRow:);
    scroll.documentView = _table;
    [stack addArrangedSubview:scroll];
    [scroll.heightAnchor constraintEqualToConstant:MIN(275,MAX(84,[_data[@"rows"] count]*28))].active = YES;
    _empty = [NSTextField labelWithString:_data[@"empty"]];
    [stack addArrangedSubview:_empty];
    [self controlTextDidChange:[NSNotification notificationWithName:NSControlTextDidChangeNotification object:_field]];
}
- (void)loadUsage:(NSStackView *)stack {
    for (NSString *value in _data[@"lines"]) {
        NSTextField *label = [NSTextField wrappingLabelWithString:value];
        label.preferredMaxLayoutWidth = 336;
        [stack addArrangedSubview:label];
    }
    if (_data[@"percent"]) {
        NSProgressIndicator *meter = [NSProgressIndicator new];
        meter.indeterminate = NO;
        meter.doubleValue = [_data[@"percent"] doubleValue];
        [meter setAccessibilityLabel:_data[@"lines"][0]];
        [stack addArrangedSubview:meter];
    }
    NSSegmentedControl *modes = [NSSegmentedControl segmentedControlWithLabels:_data[@"modes"]
        trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(segment:)];
    modes.identifier = @"mode";
    [modes setAccessibilityLabel:_data[@"scope"]];
    modes.selectedSegment = [_data[@"mode"] integerValue];
    [stack addArrangedSubview:modes];
    if ([_data[@"budgets"] count]) {
        [stack addArrangedSubview:[NSTextField labelWithString:_data[@"length"]]];
        NSPopUpButton *budgets = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
        [budgets addItemsWithTitles:_data[@"budgets"]];
        [budgets selectItemAtIndex:[_data[@"budget"] integerValue]];
        [budgets setAccessibilityLabel:_data[@"length"]];
        budgets.target = self;
        budgets.action = @selector(budget:);
        [stack addArrangedSubview:budgets];
    }
}
- (void)loadView {
    NSStackView *stack = [NSStackView new];
    stack.orientation = NSUserInterfaceLayoutOrientationVertical;
    stack.alignment = NSLayoutAttributeLeading;
    stack.edgeInsets = NSEdgeInsetsMake(12,12,12,12);
    if (_data[@"rows"]) [self loadRows:stack];
    else [self loadUsage:stack];
    for (NSDictionary *row in _data[@"buttons"]) {
        NSButton *button = [NSButton buttonWithTitle:row[@"label"] target:self action:@selector(action:)];
        button.identifier = row[@"id"];
        [stack addArrangedSubview:button];
    }
    for (NSView *child in stack.arrangedSubviews)
        [child.widthAnchor constraintEqualToConstant:336].active = YES;
    stack.frame = (NSRect){NSZeroPoint,stack.fittingSize};
    self.view = stack;
}
- (void)viewDidAppear {
    [super viewDidAppear];
    if (_field) [self.view.window makeFirstResponder:_field];
}
@end

static NSPopover *opsPresentPicker(NSWindow *window,NSDictionary *data) {
    NSView *anchor = window.contentView;
    if (!window.visible || window.attachedSheet || !anchor || ![data[@"token"] length]) return nil;
    NSRect rect = NSMakeRect([data[@"x"] doubleValue],[data[@"y"] doubleValue],
        [data[@"width"] doubleValue],[data[@"height"] doubleValue]);
    if (!anchor.flipped) rect.origin.y = NSHeight(anchor.bounds) - NSMaxY(rect);
    if (!NSIntersectsRect(rect,anchor.bounds)) return nil;
    OpsPicker *vc = [OpsPicker new];
    vc.data = data;
    NSPopover *popover = [NSPopover new];
    popover.behavior = NSPopoverBehaviorTransient;
    vc.popover = popover;
    popover.delegate = vc;
    popover.contentViewController = vc;
    [popover showRelativeToRect:rect ofView:anchor preferredEdge:anchor.flipped ? NSMinYEdge : NSMaxYEdge];
    return popover.shown ? popover : nil;
}
