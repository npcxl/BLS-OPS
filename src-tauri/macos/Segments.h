// Both switches share the same AppKit construction, state and target/action.
// AppKit manages sizing inside NSToolbar. Use the native pill size in content.
- (NSSegmentedControl *)updateSwitch:(NSSegmentedControl *)control
                              labels:(NSArray<NSString *> *)labels
                          identifier:(NSString *)identifier
                            selected:(NSInteger)selected {
    if (!control) {
        control = [NSSegmentedControl segmentedControlWithLabels:labels
            trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(chooseSegment:)];
        control.segmentStyle = NSSegmentStyleTexturedRounded;
        control.selectedSegmentBezelColor = NSColor.unemphasizedSelectedContentBackgroundColor;
        if (@available(macOS 11, *)) control.controlSize = NSControlSizeLarge;
        [control sizeToFit];
    }
    control.identifier = identifier;
    for (NSInteger i = 0; i < control.segmentCount; ++i) {
        if (![[control labelForSegment:i] isEqual:labels[i]]) {
            [control setLabel:labels[i] forSegment:i];
            [control sizeToFit];
        }
    }
    if (control.selectedSegment != selected) control.selectedSegment = selected;
    return control;
}

- (void)chooseSegment:(NSSegmentedControl *)sender {
    if (!sender.superview || sender.hidden || sender.selectedSegment < 0) return;
    if ([sender.identifier isEqual:@"mode"]) {
        [self act:sender];
    } else if (sender == _terminalSwitch) {
        emitOps([NSString stringWithFormat:@"segment:%@:%ld", sender.identifier, (long)sender.selectedSegment]);
    }
}

- (void)removeTerminalSwitch {
    [_terminalSwitch removeFromSuperview];
    _terminalSwitch = nil;
}

- (BOOL)syncSegments:(NSDictionary *)data {
    NSArray *labels = data[@"labels"];
    NSView *parent = _window.contentView;
    CGFloat width = [data[@"width"] doubleValue], height = [data[@"height"] doubleValue];
    NSInteger index = [data[@"selected"] integerValue];
    if (!parent || labels.count != 2 || index < 0 || index > 1 || ![data[@"token"] length] ||
        width < 90 || height < 20 || _window.attachedSheet) {
        [self removeTerminalSwitch];
        return NO;
    }
    _terminalSwitch = [self updateSwitch:_terminalSwitch labels:labels identifier:data[@"token"] selected:index];
    NSSegmentedControl *control = _terminalSwitch;
    [control setAccessibilityLabel:data[@"label"]];
    NSSize size = control.frame.size;
    if (size.width > width || size.height > height) {
        [self removeTerminalSwitch];
        return NO;
    }
    CGFloat midY = [data[@"y"] doubleValue] + height / 2;
    if (!parent.flipped) midY = NSHeight(parent.bounds) - midY;
    [control setFrameOrigin:NSMakePoint(round([data[@"x"] doubleValue]), round(midY - size.height/2))];
    if (!control.superview) [parent addSubview:control positioned:NSWindowAbove relativeTo:nil];
    return YES;
}
