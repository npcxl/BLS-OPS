// Main queue only. Resolve icons by type, never by a path on the user's Mac.
static NSString *opsTypeIcon(NSString *key) {
    NSImage *image = [key isEqual:@"folder"] ? [NSImage imageNamed:NSImageNameFolder] :
        [NSWorkspace.sharedWorkspace iconForFileType:[key hasPrefix:@"ext:"] ? [key substringFromIndex:4] : @""];
    if (!image) return nil;
    NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:36 pixelsHigh:36
        bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace
        bytesPerRow:0 bitsPerPixel:0];
    if (!bitmap) return nil;
    [NSGraphicsContext saveGraphicsState];
    @try {
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithBitmapImageRep:bitmap];
        [image drawInRect:NSMakeRect(0,0,36,36) fromRect:NSZeroRect operation:NSCompositingOperationCopy fraction:1];
    } @finally {
        [NSGraphicsContext restoreGraphicsState];
    }
    return [[bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}] base64EncodedStringWithOptions:0];
}

static void inputReply(NSString *token, NSString *result) {
    emitOps([NSString stringWithFormat:@"reply:%@:%@",token,result]);
}

static BOOL opsIcons(NSDictionary *data) {
    NSArray *keys = data[@"keys"];
    if (!keys.count || keys.count > 24) return NO;
    NSMutableDictionary *images = [NSMutableDictionary dictionary];
    for (NSString *key in keys) {
        if (key.length > 24 || [key containsString:@"/"]) continue;
        NSString *icon = opsTypeIcon(key);
        if (icon) images[key] = icon;
    }
    NSData *json = [NSJSONSerialization dataWithJSONObject:images options:0 error:nil];
    if (!json) return NO;
    inputReply(data[@"token"],[[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding]);
    return YES;
}

@interface OpsDateInput : NSStackView
@property(strong) NSDatePicker *picker, *calendar;
@property BOOL dateOnly;
- (instancetype)initWithData:(NSDictionary *)data;
@end
@implementation OpsDateInput
- (instancetype)initWithData:(NSDictionary *)data {
    if (!(self = [super initWithFrame:NSZeroRect])) return nil;
    _dateOnly = [data[@"dateOnly"] boolValue];
    self.orientation = NSUserInterfaceLayoutOrientationVertical;
    self.alignment = NSLayoutAttributeCenterX;
    self.spacing = 16;
    self.edgeInsets = NSEdgeInsetsMake(6, 12, 6, 12);
    _picker = [NSDatePicker new];
    _picker.datePickerStyle = NSDatePickerStyleTextFieldAndStepper;
    _picker.datePickerElements = _dateOnly
        ? NSDatePickerElementFlagYearMonthDay
        : (NSDatePickerElementFlagYearMonthDay | NSDatePickerElementFlagHourMinute);
    if (@available(macOS 11, *)) _picker.controlSize = NSControlSizeLarge;
    _picker.font = [NSFont monospacedDigitSystemFontOfSize:20 weight:NSFontWeightMedium];
    _picker.locale = [NSLocale localeWithLocaleIdentifier:data[@"locale"]];
    _picker.timeZone = NSTimeZone.localTimeZone;
    _picker.dateValue = [NSDate dateWithTimeIntervalSince1970:[data[@"value"] doubleValue]/1000];
    _picker.target = self;
    _picker.action = @selector(sync:);
    _calendar = [NSDatePicker new];
    _calendar.datePickerStyle = NSDatePickerStyleClockAndCalendar;
    _calendar.datePickerElements = NSDatePickerElementFlagYearMonthDay;
    if (@available(macOS 11, *)) _calendar.controlSize = NSControlSizeLarge;
    _calendar.font = [NSFont systemFontOfSize:13.5];
    _calendar.locale = _picker.locale;
    _calendar.timeZone = _picker.timeZone;
    _calendar.dateValue = _picker.dateValue;
    if ([data[@"min"] isKindOfClass:NSNumber.class]) {
        NSDate *minDate = [NSDate dateWithTimeIntervalSince1970:[data[@"min"] doubleValue]/1000];
        _picker.minDate = minDate;
        _calendar.minDate = minDate;
    }
    _calendar.target = self;
    _calendar.action = @selector(sync:);
    [_calendar sizeToFit];
    // The graphical NSDatePicker has a fixed intrinsic grid. Scale the parent
    // coordinate system so AppKit also maps clicks and accessibility frames.
    NSSize grid = _calendar.frame.size;
    CGFloat scale = 1.80;
    NSSize enlarged = NSMakeSize(ceil(grid.width*scale),ceil(grid.height*scale));
    NSView *host = [[NSView alloc] initWithFrame:(NSRect){NSZeroPoint,enlarged}];
    host.bounds = (NSRect){NSZeroPoint,grid};
    [host addSubview:_calendar];
    [host.widthAnchor constraintEqualToConstant:enlarged.width].active = YES;
    [host.heightAnchor constraintEqualToConstant:enlarged.height].active = YES;
    [self addArrangedSubview:host];
    [_picker sizeToFit];
    [self addArrangedSubview:_picker];
    NSArray *shortcuts = data[@"shortcuts"];
    if (!_dateOnly && [shortcuts isKindOfClass:NSArray.class] && shortcuts.count) {
        NSSegmentedControl *quick = [NSSegmentedControl segmentedControlWithLabels:shortcuts
            trackingMode:NSSegmentSwitchTrackingMomentary target:self action:@selector(offset:)];
        if (@available(macOS 11, *)) quick.controlSize = NSControlSizeLarge;
        [quick sizeToFit];
        [self addArrangedSubview:quick];
    }
    [self setFrameSize:self.fittingSize];
    return self;
}
- (void)sync:(NSDatePicker *)source {
    if (source == _calendar && !_dateOnly) {
        NSCalendar *cal = NSCalendar.currentCalendar;
        NSDateComponents *time = [cal components:NSCalendarUnitHour|NSCalendarUnitMinute fromDate:_picker.dateValue];
        NSDate *date = [cal dateBySettingHour:time.hour minute:time.minute second:0 ofDate:_calendar.dateValue options:0];
        if (date) _picker.dateValue = date;
    } else if (source == _calendar) {
        _picker.dateValue = _calendar.dateValue;
    }
    _calendar.dateValue = _picker.dateValue;
}
- (void)offset:(NSSegmentedControl *)control {
    NSInteger n = control.selectedSegment;
    if (n < 0 || n > 2) return;
    NSTimeInterval minutes = floor(NSDate.date.timeIntervalSince1970/60) + [@[@10,@30,@60][n] integerValue];
    _picker.dateValue = [NSDate dateWithTimeIntervalSince1970:minutes*60];
    [self sync:_picker];
}
@end

// Bind the destructive button to the actual field while editing. Check the phrase
// again at completion, including for accessibility or programmatic actions.
@interface OpsPhraseField : NSTextField <NSTextFieldDelegate>
@property(copy) NSString *phrase;
@property(weak) NSButton *confirm;
- (BOOL)matches;
@end
@implementation OpsPhraseField
- (BOOL)matches {
    return [[self.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet]
        isEqualToString:_phrase];
}
- (void)controlTextDidChange:(NSNotification *)note {
    _confirm.enabled = self.matches && ![(NSTextView *)self.currentEditor hasMarkedText];
}
@end

// Keep paths selectable and aligned with their source. The alert buttons
// stay outside the scroller, including on a short display.
static NSView *opsSummaryView(NSArray *rows, NSWindow *parent) {
    CGFloat width = MIN(462, MAX(260, NSWidth(parent.contentLayoutRect)-88));
    CGFloat labelWidth = floor(width * 0.30);
    NSGridView *grid = [NSGridView new];
    grid.rowSpacing = 9;
    grid.columnSpacing = 14;
    grid.yPlacement = NSGridCellPlacementTop;
    for (NSDictionary *row in rows) {
        NSTextField *caption = [NSTextField wrappingLabelWithString:row[@"label"]];
        caption.alignment = NSTextAlignmentRight;
        caption.textColor = NSColor.secondaryLabelColor;
        caption.preferredMaxLayoutWidth = labelWidth;
        [caption.widthAnchor constraintEqualToConstant:labelWidth].active = YES;
        NSTextField *value = [NSTextField wrappingLabelWithString:row[@"value"]];
        value.selectable = YES;
        if ([row[@"path"] boolValue]) {
            value.font = [NSFont monospacedSystemFontOfSize:12 weight:NSFontWeightRegular];
            value.lineBreakMode = NSLineBreakByCharWrapping;
        } else if (grid.numberOfRows == 0) {
            value.font = [NSFont systemFontOfSize:NSFont.systemFontSize weight:NSFontWeightSemibold];
        }
        CGFloat valueWidth = width - labelWidth - grid.columnSpacing;
        value.preferredMaxLayoutWidth = valueWidth;
        [value.widthAnchor constraintEqualToConstant:valueWidth].active = YES;
        [grid addRowWithViews:@[caption,value]];
    }
    CGFloat height = ceil(grid.fittingSize.height);
    grid.frame = NSMakeRect(0,0,width,height);
    CGFloat limit = MIN(330, MAX(110,NSHeight(parent.contentLayoutRect)-240));
    if (height <= limit) return grid;
    CGFloat gutter = NSScroller.preferredScrollerStyle == NSScrollerStyleLegacy
        ? [NSScroller scrollerWidthForControlSize:NSControlSizeRegular scrollerStyle:NSScrollerStyleLegacy] : 0;
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,width+gutter+8,limit)];
    scroll.drawsBackground = NO;
    scroll.hasVerticalScroller = YES;
    scroll.documentView = grid;
    [scroll.contentView scrollToPoint:NSMakePoint(0,grid.flipped ? 0 : height-limit)];
    return scroll;
}

// Keep the actions reachable even for long lists, host keys or server errors.
static void opsAlertText(NSAlert *alert, NSString *body, NSView *field) {
    if (body.length > 480 || [body componentsSeparatedByString:@"\n"].count > 5) {
        NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,360,154)];
        scroll.hasVerticalScroller = YES;
        NSTextView *text = [[NSTextView alloc] initWithFrame:NSMakeRect(0,0,scroll.contentSize.width,154)];
        text.editable = NO;
        text.selectable = YES;
        text.verticallyResizable = YES;
        text.autoresizingMask = NSViewWidthSizable;
        text.textContainer.widthTracksTextView = YES;
        text.string = body;
        scroll.documentView = text;
        if (field) {
            NSStackView *stack = [NSStackView stackViewWithViews:@[scroll, field]];
            stack.orientation = NSUserInterfaceLayoutOrientationVertical;
            [scroll.widthAnchor constraintEqualToConstant:360].active = YES;
            [scroll.heightAnchor constraintEqualToConstant:154].active = YES;
            [field.widthAnchor constraintEqualToConstant:360].active = YES;
            alert.accessoryView = stack;
        } else alert.accessoryView = scroll;
    } else {
        alert.informativeText = body ?: @"";
        if (field) alert.accessoryView = field;
    }
}
static BOOL opsInput(NSWindow *window, NSDictionary *data) {
    NSString *token = data[@"token"];
    if (!window || window.attachedSheet || !token.length) return NO;
    BOOL date = [data[@"kind"] isEqual:@"dateInput"];
    NSAlert *alert = [NSAlert new];
    alert.messageText = data[@"title"];
    alert.informativeText = data[@"hint"];
    [alert addButtonWithTitle:data[@"confirm"]];
    [alert addButtonWithTitle:data[@"cancel"]];
    NSTextField *name = nil;
    OpsDateInput *time = nil;
    if (date) {
        time = [[OpsDateInput alloc] initWithData:data];
        alert.accessoryView = time;
        if ([data[@"clear"] length]) [alert addButtonWithTitle:data[@"clear"]];
    } else {
        name = [[NSTextField alloc] initWithFrame:NSMakeRect(0,0,300,25)];
        name.stringValue = data[@"value"];
        name.cell.usesSingleLineMode = YES;
        name.placeholderString = data[@"hint"];
        [name setAccessibilityLabel:data[@"hint"]];
        alert.accessoryView = name;
    }
    alert.window.identifier = token;
    alert.window.initialFirstResponder = date ? (NSView *)time.picker : name;
    [alert beginSheetModalForWindow:window completionHandler:^(NSModalResponse response) {
        if (date && response == NSAlertThirdButtonReturn) inputReply(token,@"ok:0");
        else if (response != NSAlertFirstButtonReturn) inputReply(token,@"cancel");
        else if (date) inputReply(token,[NSString stringWithFormat:@"ok:%.0f",time.picker.dateValue.timeIntervalSince1970*1000]);
        else inputReply(token, [@"ok:" stringByAppendingString:name.stringValue]);
    }];
    return YES;
}
