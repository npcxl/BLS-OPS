// A short-lived, native form. All validation and operations are owned by the
// original React controller. A form returns one response to its creating view.
@interface OpsCreationSheet : NSWindowController <NSTextFieldDelegate,NSTextViewDelegate>
@property(strong) NSMutableDictionary<NSString *,NSView *> *inputs;
@property(copy) NSDictionary *spec;
@property(copy) NSDictionary *answer;
@property(strong) NSButton *primary;
@property(strong) NSButton *test;
@end

@implementation OpsCreationSheet
- (NSString *)value:(NSString *)key {
    NSView *v = _inputs[key];
    if ([v isKindOfClass:NSPopUpButton.class]) return [(NSPopUpButton *)v selectedItem].representedObject ?: @"";
    if ([v isKindOfClass:NSButton.class]) return [(NSButton *)v state] == NSControlStateValueOn ? @"1" : @"0";
    if ([v isKindOfClass:NSDatePicker.class])
        return [NSString stringWithFormat:@"%.0f", [(NSDatePicker *)v dateValue].timeIntervalSince1970 * 1000];
    if ([v isKindOfClass:NSScrollView.class]) return [(NSTextView *)[(NSScrollView *)v documentView] string];
    return [(NSTextField *)v stringValue] ?: @"";
}
- (void)validate {
    BOOL ok = YES, test = YES;
    for (NSDictionary *field in _spec[@"fields"]) {
        NSString *value = [[self value:field[@"key"]] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        if (!value.length) {
            if ([field[@"required"] boolValue]) ok = NO;
            if ([field[@"testRequired"] boolValue]) test = NO;
        }
    }
    _primary.enabled = ok;
    _test.enabled = test;
}
- (void)textDidChange:(NSNotification *)notification { [self validate]; }
- (void)changed:(id)sender {
    if (_inputs[@"minutes"]) {
        [(NSTextField *)_inputs[@"minutes"] setEnabled:[[self value:@"repeat"] isEqual:@"interval"]];
    }
    [self validate];
}
- (void)controlTextDidChange:(NSNotification *)notification {
    // A key entered for one provider must not follow a pasted endpoint.
    if (notification.object == _inputs[@"url"]) [(NSTextField *)_inputs[@"secret"] setStringValue:@""];
    [self validate];
}
- (void)finish:(NSButton *)button {
    if (!button.enabled || !self.window.sheetParent) return;
    if ([self.window.firstResponder isKindOfClass:NSTextView.class] &&
        [(NSTextView *)self.window.firstResponder hasMarkedText]) return;
    if (![button.identifier isEqual:@"cancel"]) {
        if (![self.window makeFirstResponder:nil]) return;
        [self validate];
        if (!button.enabled) return;
        NSMutableDictionary *values = [NSMutableDictionary new];
        for (NSString *key in _inputs) values[key] = [self value:key];
        _answer = @{@"action":button.identifier,@"values":values};
    }
    [self.window.sheetParent endSheet:self.window returnCode:_answer ? NSModalResponseOK : NSModalResponseCancel];
}
- (NSButton *)button:(NSString *)identifier {
    NSString *title = _spec[identifier];
    NSButton *button = [NSButton buttonWithTitle:title target:self action:@selector(finish:)];
    button.identifier = identifier;
    if ([identifier isEqual:@"cancel"]) button.keyEquivalent = @"\033";
    return button;
}
- (NSView *)field:(NSDictionary *)f {
    NSString *type = f[@"type"], *key = f[@"key"], *value = f[@"value"] ?: @"";
    NSView *v;
    if ([type isEqual:@"choice"]) {
        NSPopUpButton *popup = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
        popup.autoenablesItems = NO;
        for (NSArray *row in f[@"options"]) {
            // addItemWithTitle: collapses duplicate names. IDs must remain distinct.
            NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:row[1] action:nil keyEquivalent:@""];
            item.representedObject = row[0];
            [popup.menu addItem:item];
            if ([value isEqual:row[0]]) [popup selectItem:item];
        }
        popup.target = self;
        popup.action = @selector(changed:);
        v = popup;
    } else if ([type isEqual:@"check"]) {
        NSButton *button = [NSButton checkboxWithTitle:f[@"label"] target:self action:@selector(changed:)];
        button.state = [value isEqual:@"1"] ? NSControlStateValueOn : NSControlStateValueOff;
        v = button;
    } else if ([type isEqual:@"time"]) {
        NSDatePicker *picker = [NSDatePicker new];
        picker.datePickerStyle = NSDatePickerStyleTextFieldAndStepper;
        picker.datePickerElements = NSDatePickerElementFlagYearMonthDay | NSDatePickerElementFlagHourMinute;
        picker.dateValue = [NSDate dateWithTimeIntervalSince1970:value.doubleValue/1000];
        picker.locale = NSLocale.currentLocale;
        picker.controlSize = NSControlSizeRegular;
        picker.font = [NSFont systemFontOfSize:15];
        [picker.heightAnchor constraintGreaterThanOrEqualToConstant:30].active = YES;
        v = picker;
    } else if ([type isEqual:@"memo"]) {
        NSScrollView *scroll = [NSTextView scrollableTextView];
        NSTextView *text = scroll.documentView;
        text.richText = NO;
        text.textContainerInset = NSMakeSize(5, 7);
        text.textContainer.widthTracksTextView = YES;
        text.delegate = self;
        text.font = [NSFont systemFontOfSize:NSFont.systemFontSize];
        text.string = value;
        [scroll.heightAnchor constraintEqualToConstant:106].active = YES;
        scroll.borderType = NSBezelBorder;
        v = scroll;
    } else {
        NSTextField *text = [type isEqual:@"secret"] ? [NSSecureTextField new] : [NSTextField new];
        text.cell.usesSingleLineMode = YES;
        text.stringValue = value;
        text.placeholderString = f[@"placeholder"];
        text.delegate = self;
        v = text;
    }
    v.identifier = key;
    [v setAccessibilityLabel:f[@"label"]];
    [v setContentCompressionResistancePriority:NSLayoutPriorityDefaultLow forOrientation:NSLayoutConstraintOrientationHorizontal];
    return v;
}
- (BOOL)present:(NSDictionary *)spec parent:(NSWindow *)parent {
    if (!parent || parent.attachedSheet || ![spec[@"token"] length] || ![spec[@"fields"] count]) return NO;
    _spec = spec;
    _inputs = [NSMutableDictionary new];
    NSPanel *win = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,550,360)
        styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
    self.window = win;
    win.identifier = spec[@"token"];
    win.title = spec[@"title"];
    win.titleVisibility = NSWindowTitleHidden;
    win.tabbingMode = NSWindowTabbingModeDisallowed;
    win.releasedWhenClosed = NO;
    NSStackView *stack = [NSStackView new];
    stack.orientation = NSUserInterfaceLayoutOrientationVertical;
    stack.alignment = NSLayoutAttributeLeading;
    stack.spacing = 15;
    NSTextField *heading = [NSTextField labelWithString:win.title];
    heading.font = [NSFont boldSystemFontOfSize:NSFont.systemFontSize];
    [stack addArrangedSubview:heading];
    NSGridView *grid = [NSGridView new];
    grid.rowSpacing = 12;
    grid.columnSpacing = 16;
    // Budget both columns from the parent, including the longest translated
    // label. Long host names truncate in the button, not in the popup menu.
    CGFloat available = NSWidth(parent.contentLayoutRect);
    CGFloat width = MIN(632, MAX(420, floor(available) - 92));
    CGFloat labelWidth = 0;
    for (NSDictionary *f in spec[@"fields"]) {
        if ([f[@"type"] isEqual:@"check"]) continue;
        NSTextField *label = [NSTextField labelWithString:f[@"label"]];
        labelWidth = MAX(labelWidth, ceil(label.intrinsicContentSize.width) + 2);
    }
    labelWidth = MIN(labelWidth, floor(width * 0.30));
    CGFloat inputWidth = width - labelWidth - grid.columnSpacing;
    for (NSDictionary *f in spec[@"fields"]) {
        NSView *control = [self field:f];
        if (!_inputs.count) win.initialFirstResponder = control;
        _inputs[f[@"key"]] = control;
        NSString *label = [f[@"type"] isEqual:@"check"] ? @"" : f[@"label"];
        NSTextField *caption = [NSTextField wrappingLabelWithString:label];
        caption.alignment = NSTextAlignmentRight;
        caption.preferredMaxLayoutWidth = labelWidth;
        [caption.widthAnchor constraintEqualToConstant:labelWidth].active = YES;
        [control.widthAnchor constraintEqualToConstant:inputWidth].active = YES;
        NSGridRow *row = [grid addRowWithViews:@[caption,control]];
        if ([f[@"type"] isEqual:@"memo"]) row.yPlacement = NSGridCellPlacementTop;
    }
    [grid columnAtIndex:0].xPlacement = NSGridCellPlacementTrailing;
    grid.yPlacement = NSGridCellPlacementCenter;
    [stack addArrangedSubview:grid];
    if ([spec[@"hint"] length]) {
        NSTextField *hint = [NSTextField wrappingLabelWithString:spec[@"hint"]];
        hint.selectable = YES;
        hint.textColor = NSColor.secondaryLabelColor;
        hint.preferredMaxLayoutWidth = width;
        [hint.widthAnchor constraintEqualToConstant:width].active = YES;
        [stack addArrangedSubview:hint];
    }
    NSStackView *buttons = [NSStackView new];
    [buttons addArrangedSubview:[self button:@"detail"]];
    if ([spec[@"test"] length]) {
        _test = [self button:@"test"];
        [buttons addArrangedSubview:_test];
    }
    [buttons addArrangedSubview:[NSView new]];
    [buttons addArrangedSubview:[self button:@"cancel"]];
    _primary = [self button:@"primary"];
    if (![spec[@"explicit"] boolValue]) _primary.keyEquivalent = @"\r";
    [buttons addArrangedSubview:_primary];
    [self changed:nil];
    // NSPopUpButton bezels and the focus ring extend past their alignment
    // rectangles. Keep them inside the clip view even at the scroll limits.
    const CGFloat inset = 10, margin = 26;
    CGFloat contentHeight = ceil(stack.fittingSize.height) + inset * 2;
    CGFloat footerHeight = ceil(buttons.fittingSize.height);
    CGFloat bottom = footerHeight + 30;
    CGFloat height = MIN(contentHeight, MAX(180,NSHeight(parent.contentLayoutRect)-bottom-60));
    BOOL overflow = height < contentHeight;
    CGFloat gutter = overflow && NSScroller.preferredScrollerStyle == NSScrollerStyleLegacy
        ? [NSScroller scrollerWidthForControlSize:NSControlSizeRegular scrollerStyle:NSScrollerStyleLegacy] : 0;
    CGFloat innerWidth = MAX(width,ceil(buttons.fittingSize.width));
    CGFloat left = margin + floor((innerWidth - width) / 2);
    [win setContentSize:NSMakeSize(innerWidth + 2*margin + gutter, height + bottom + 16)];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:
        NSMakeRect(left-inset,bottom,width+2*inset+gutter,height)];
    scroll.hasVerticalScroller = overflow;
    scroll.drawsBackground = NO;
    NSView *document = [[NSView alloc] initWithFrame:NSMakeRect(0,0,width+2*inset,contentHeight)];
    stack.frame = NSMakeRect(inset,inset,width,contentHeight-2*inset);
    [document addSubview:stack];
    scroll.documentView = document;
    [scroll.contentView scrollToPoint:NSMakePoint(0,contentHeight-height)];
    [win.contentView addSubview:scroll];
    buttons.frame = NSMakeRect(margin,18,innerWidth,footerHeight);
    [win.contentView addSubview:buttons];
    [parent beginSheet:win completionHandler:^(NSModalResponse response) {
        NSString *reply = @"cancel";
        if (response == NSModalResponseOK && self.answer) {
            NSData *data = [NSJSONSerialization dataWithJSONObject:self.answer options:0 error:nil];
            if (data) reply = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
        }
        [(NSSecureTextField *)self.inputs[@"secret"] setStringValue:@""];
        self.answer = nil;
        inputReply(spec[@"token"],reply);
    }];
    return YES;
}
@end
