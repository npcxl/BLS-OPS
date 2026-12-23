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
- (NSTableRowView *)tableView:(NSTableView *)table rowViewForRow:(NSInteger)row {
    OpsRoundedRowView *view = [table makeViewWithIdentifier:@"opsRow" owner:self];
    if (!view) {
        view = [OpsRoundedRowView new];
        view.identifier = @"opsRow";
    }
    return view;
}
- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)col row:(NSInteger)row {
    NSDictionary *r = _visible[row];
    NSString *title = [r[@"label"] isKindOfClass:NSString.class] ? r[@"label"] : @"";
    NSString *hint = [r[@"hint"] isKindOfClass:NSString.class] ? r[@"hint"] : @"";
    BOOL checked = [r[@"checked"] boolValue];

    NSTextField *label = [NSTextField labelWithString:title];
    label.font = [NSFont systemFontOfSize:13 weight:checked ? NSFontWeightMedium : NSFontWeightRegular];
    label.textColor = NSColor.labelColor;
    label.lineBreakMode = NSLineBreakByTruncatingTail;
    [label setContentCompressionResistancePriority:NSLayoutPriorityDefaultLow forOrientation:NSLayoutConstraintOrientationHorizontal];

    NSStackView *rowView = [NSStackView new];
    rowView.orientation = NSUserInterfaceLayoutOrientationHorizontal;
    rowView.alignment = NSLayoutAttributeCenterY;
    rowView.spacing = 8;
    rowView.edgeInsets = NSEdgeInsetsMake(0, 10, 0, 10);
    [rowView addArrangedSubview:label];

    NSView *spacer = [NSView new];
    [spacer setContentHuggingPriority:1 forOrientation:NSLayoutConstraintOrientationHorizontal];
    [rowView addArrangedSubview:spacer];

    if (hint.length) {
        NSTextField *hintLabel = [NSTextField labelWithString:hint];
        hintLabel.font = [NSFont systemFontOfSize:11 weight:NSFontWeightRegular];
        hintLabel.textColor = NSColor.secondaryLabelColor;
        hintLabel.lineBreakMode = NSLineBreakByTruncatingTail;
        [hintLabel setContentHuggingPriority:NSLayoutPriorityRequired forOrientation:NSLayoutConstraintOrientationHorizontal];
        [rowView addArrangedSubview:hintLabel];
    }

    if (checked) {
        NSImage *img = symbol(@"checkmark", nil);
        if (@available(macOS 11, *)) {
            NSImageSymbolConfiguration *cfg = [NSImageSymbolConfiguration configurationWithPointSize:11.5 weight:NSFontWeightSemibold];
            img = [img imageWithSymbolConfiguration:cfg] ?: img;
        }
        if (img) {
            NSImageView *check = [NSImageView imageViewWithImage:img];
            check.contentTintColor = NSColor.labelColor;
            [check setContentHuggingPriority:NSLayoutPriorityRequired forOrientation:NSLayoutConstraintOrientationHorizontal];
            [rowView addArrangedSubview:check];
        }
    }

    rowView.toolTip = hint.length ? [NSString stringWithFormat:@"%@ (%@)", title, hint] : title;
    return rowView;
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
    _field.focusRingType = NSFocusRingTypeNone;
    _field.placeholderString = _data[@"search"];
    [_field setAccessibilityLabel:_field.placeholderString];
    _field.delegate = self;
    [stack addArrangedSubview:_field];
    NSScrollView *scroll = [NSScrollView new];
    scroll.drawsBackground = NO;
    scroll.borderType = NSNoBorder;
    scroll.hasVerticalScroller = YES;
    scroll.autohidesScrollers = YES;
    _table = [NSTableView new];
    _table.headerView = nil;
    _table.backgroundColor = NSColor.clearColor;
    _table.intercellSpacing = NSZeroSize;
    _table.rowHeight = 30;
    if (@available(macOS 11, *)) _table.style = NSTableViewStyleInset;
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
    NSInteger shownRows = MIN(10, (NSInteger)[_data[@"rows"] count]);
    [scroll.heightAnchor constraintEqualToConstant:MIN(300,MAX(84,shownRows*30))].active = YES;
    _empty = [NSTextField labelWithString:_data[@"empty"]];
    _empty.textColor = NSColor.secondaryLabelColor;
    _empty.alignment = NSTextAlignmentCenter;
    _empty.font = [NSFont systemFontOfSize:12];
    [stack addArrangedSubview:_empty];
    [self controlTextDidChange:[NSNotification notificationWithName:NSControlTextDidChangeNotification object:_field]];
}
- (void)loadUsage:(NSStackView *)stack {
    NSArray *lines = _data[@"lines"];
    for (NSUInteger i = 0; i < lines.count; i++) {
        NSTextField *label = [NSTextField wrappingLabelWithString:lines[i]];
        label.font = [NSFont systemFontOfSize:i == 0 ? 13 : 11.5 weight:i == 0 ? NSFontWeightSemibold : NSFontWeightRegular];
        label.textColor = i == 0 ? NSColor.labelColor : NSColor.secondaryLabelColor;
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
    if ([_data[@"budgets"] count]) {
        NSTextField *budgetTitle = [NSTextField labelWithString:_data[@"length"]];
        budgetTitle.font = [NSFont systemFontOfSize:11.5];
        budgetTitle.textColor = NSColor.secondaryLabelColor;
        [stack addArrangedSubview:budgetTitle];
        NSPopUpButton *budgets = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
        [budgets addItemsWithTitles:_data[@"budgets"]];
        [budgets selectItemAtIndex:[_data[@"budget"] integerValue]];
        [budgets setAccessibilityLabel:_data[@"length"]];
        budgets.target = self;
        budgets.action = @selector(budget:);
        [stack addArrangedSubview:budgets];
    }
    NSSegmentedControl *modes = [NSSegmentedControl segmentedControlWithLabels:_data[@"modes"]
        trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(segment:)];
    modes.identifier = @"mode";
    [modes setAccessibilityLabel:_data[@"scope"]];
    modes.selectedSegment = [_data[@"mode"] integerValue];
    [stack addArrangedSubview:modes];
}
- (void)loadView {
    NSStackView *stack = [NSStackView new];
    stack.orientation = NSUserInterfaceLayoutOrientationVertical;
    stack.alignment = NSLayoutAttributeLeading;
    stack.spacing = 8;
    stack.edgeInsets = NSEdgeInsetsMake(10,10,10,10);
    if (_data[@"rows"]) [self loadRows:stack];
    else [self loadUsage:stack];
    NSArray *buttons = _data[@"buttons"];
    if (buttons.count) {
        NSBox *sep = [NSBox new];
        sep.boxType = NSBoxSeparator;
        [stack addArrangedSubview:sep];
        for (NSDictionary *row in buttons) {
            NSButton *button = [NSButton buttonWithTitle:row[@"label"] target:self action:@selector(action:)];
            button.identifier = row[@"id"];
            button.bordered = NO;
            button.alignment = NSTextAlignmentLeft;
            button.font = [NSFont systemFontOfSize:12.5 weight:NSFontWeightMedium];
            button.contentTintColor = NSColor.secondaryLabelColor;
            NSImage *chevron = symbol(@"chevron.right", nil);
            if (@available(macOS 11, *)) {
                NSImageSymbolConfiguration *cfg = [NSImageSymbolConfiguration configurationWithPointSize:11 weight:NSFontWeightMedium];
                chevron = [chevron imageWithSymbolConfiguration:cfg] ?: chevron;
            }
            if (chevron) {
                button.image = chevron;
                button.imagePosition = NSImageRight;
            }
            [button.heightAnchor constraintEqualToConstant:28].active = YES;
            [stack addArrangedSubview:button];
        }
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
