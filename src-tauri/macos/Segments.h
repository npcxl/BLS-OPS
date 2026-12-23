// Both toolbar and in-content switches share real AppKit NSSegmentedControl instances.
// AppKit manages sizing inside NSToolbar; in-content slots fall back cleanly if clipped or occluded.
- (NSSegmentedControl *)updateSwitch:(NSSegmentedControl *)control
                              labels:(NSArray<NSString *> *)labels
                          identifier:(NSString *)identifier
                            selected:(NSInteger)selected
                               small:(BOOL)small
                            disabled:(NSArray<NSNumber *> *)disabled {
    if (control && control.segmentCount != (NSInteger)labels.count) {
        [control removeFromSuperview];
        control = nil;
    }
    if (!control) {
        control = [NSSegmentedControl segmentedControlWithLabels:labels
            trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(chooseSegment:)];
        control.segmentStyle = NSSegmentStyleTexturedRounded;
        control.selectedSegmentBezelColor = NSColor.unemphasizedSelectedContentBackgroundColor;
        if (@available(macOS 11, *)) control.controlSize = small ? NSControlSizeSmall : NSControlSizeLarge;
        [control sizeToFit];
    }
    control.identifier = identifier;
    BOOL resized = NO;
    for (NSInteger i = 0; i < control.segmentCount; ++i) {
        if (![[control labelForSegment:i] isEqual:labels[i]]) {
            [control setLabel:labels[i] forSegment:i];
            resized = YES;
        }
        BOOL enabled = ![disabled isKindOfClass:NSArray.class] || i >= (NSInteger)disabled.count || ![disabled[i] boolValue];
        if ([control isEnabledForSegment:i] != enabled) [control setEnabled:enabled forSegment:i];
    }
    if (resized) [control sizeToFit];
    if (control.selectedSegment != selected) control.selectedSegment = selected;
    return control;
}

- (NSSegmentedControl *)updateSwitch:(NSSegmentedControl *)control
                              labels:(NSArray<NSString *> *)labels
                          identifier:(NSString *)identifier
                            selected:(NSInteger)selected {
    return [self updateSwitch:control labels:labels identifier:identifier selected:selected small:NO disabled:nil];
}

- (void)chooseSegment:(NSSegmentedControl *)sender {
    if (!sender.superview || sender.hidden || sender.selectedSegment < 0) return;
    if ([sender.identifier isEqual:@"mode"]) {
        [self act:sender];
    } else if (sender.identifier.length && _segmentControls[sender.identifier] == sender) {
        emitOps([NSString stringWithFormat:@"segment:%@:%ld", sender.identifier, (long)sender.selectedSegment]);
    }
}

- (void)removeSegmentControl:(NSString *)token {
    if (!token.length) return;
    NSView *host = _segmentHosts[token];
    NSSegmentedControl *control = _segmentControls[token];
    if (control) {
        [control removeFromSuperview];
        [_segmentControls removeObjectForKey:token];
    }
    if (host) {
        [host removeFromSuperview];
        [_segmentHosts removeObjectForKey:token];
    }
}

- (void)removeAllSegmentControls {
    for (NSSegmentedControl *control in _segmentControls.allValues) {
        [control removeFromSuperview];
    }
    [_segmentControls removeAllObjects];
    for (NSView *host in _segmentHosts.allValues) {
        [host removeFromSuperview];
    }
    [_segmentHosts removeAllObjects];
}

- (BOOL)syncSegments:(NSDictionary *)data {
    if (!_segmentControls) _segmentControls = [NSMutableDictionary dictionary];
    if (!_segmentHosts) _segmentHosts = [NSMutableDictionary dictionary];
    NSString *token = [data[@"token"] isKindOfClass:NSString.class] ? data[@"token"] : @"";
    if (!token.length) {
        [self removeAllSegmentControls];
        return NO;
    }
    NSArray *labels = data[@"labels"];
    NSView *parent = _window.contentView;
    CGFloat width = [data[@"width"] doubleValue], height = [data[@"height"] doubleValue];
    NSInteger index = [data[@"selected"] integerValue];
    if (_window.attachedSheet) {
        [self removeAllSegmentControls];
        return NO;
    }
    if (!parent || ![labels isKindOfClass:NSArray.class] || labels.count < 2 || labels.count > 6 ||
        index < 0 || index >= (NSInteger)labels.count || width < 48 || height < 18) {
        [self removeSegmentControl:token];
        return NO;
    }
    BOOL small = [data[@"small"] boolValue];
    BOOL fullWidth = [data[@"fullWidth"] boolValue];
    NSArray *disabled = [data[@"disabled"] isKindOfClass:NSArray.class] ? data[@"disabled"] : nil;
    NSSegmentedControl *existing = _segmentControls[token];
    NSSegmentedControl *control = [self updateSwitch:existing labels:labels identifier:token selected:index small:small disabled:disabled];
    if (existing && existing != control) {
        NSView *staleHost = _segmentHosts[token];
        if (staleHost) {
            [staleHost removeFromSuperview];
            [_segmentHosts removeObjectForKey:token];
        }
    }
    _segmentControls[token] = control;
    if ([data[@"label"] isKindOfClass:NSString.class] && [data[@"label"] length]) {
        [control setAccessibilityLabel:data[@"label"]];
    }
    if (@available(macOS 10.13, *)) {
        control.segmentDistribution = fullWidth ? NSSegmentDistributionFillEqually : NSSegmentDistributionFit;
    }
    [control sizeToFit];
    NSSize size = control.frame.size;
    if (size.width > width + 2 || size.height > height + 2) {
        [self removeSegmentControl:token];
        return NO;
    }
    if (fullWidth) {
        size.width = round(width);
        [control setFrameSize:size];
    }
    CGFloat x = [data[@"x"] doubleValue];
    if (!fullWidth && [data[@"center"] boolValue]) x += MAX(0, (width - size.width) / 2);
    CGFloat midY = [data[@"y"] doubleValue] + height / 2;
    if (!parent.flipped) midY = NSHeight(parent.bounds) - midY;
    NSRect frame = NSMakeRect(round(x), round(midY - size.height / 2), size.width, size.height);
    NSView *host = _segmentHosts[token];
    BOOL useGlass = hasNativeGlass(_glass);
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
    if (useGlass) {
        if (@available(macOS 26, *)) {
            if (!host) {
                [control removeFromSuperview];
                NSGlassEffectView *glass = [[NSGlassEffectView alloc] initWithFrame:frame];
                glass.wantsLayer = YES;
                glass.layer.masksToBounds = YES;
                glass.layer.backgroundColor = NSColor.clearColor.CGColor;
                glass.contentView = control;
                host = glass;
                _segmentHosts[token] = host;
            }
            CGFloat radius = floor(size.height / 2.0);
            NSGlassEffectView *glass = (NSGlassEffectView *)host;
            glass.cornerRadius = radius;
            glass.layer.cornerRadius = radius;
            glass.frame = frame;
            control.frame = NSMakeRect(0, 0, size.width, size.height);
            if (!glass.superview) [parent addSubview:glass positioned:NSWindowAbove relativeTo:nil];
            return YES;
        }
    }
#endif
    if (host) {
        [control removeFromSuperview];
        [host removeFromSuperview];
        [_segmentHosts removeObjectForKey:token];
    }
    control.frame = frame;
    if (!control.superview) [parent addSubview:control positioned:NSWindowAbove relativeTo:nil];
    return YES;
}
