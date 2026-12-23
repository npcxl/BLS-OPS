// One AppKit control for both the toolbar and content. Slots own layout only.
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
    }
    control.identifier = identifier;
    if (control.segmentCount != (NSInteger)labels.count) control.segmentCount = labels.count;
    for (NSInteger i = 0; i < control.segmentCount; ++i) {
        if (![[control labelForSegment:i] isEqual:labels[i]]) [control setLabel:labels[i] forSegment:i];
    }
    if (control.selectedSegment != selected) control.selectedSegment = selected;
    [control sizeToFit];
    return control;
}

- (void)chooseSegment:(NSSegmentedControl *)sender {
    NSInteger index = sender.selectedSegment;
    if (!sender.superview || sender.hidden || index < 0 || ![sender isEnabledForSegment:index]) return;
    if ([sender.identifier isEqual:@"mode"]) {
        [self act:sender];
    } else if (_segmentControls[sender.identifier] == sender) {
        emitOps([NSString stringWithFormat:@"segment:%@:%ld", sender.identifier, (long)index]);
    }
}

- (void)removeSegmentControl:(NSString *)token {
    NSSegmentedControl *control = _segmentControls[token];
    NSScrollView *scroll = control.enclosingScrollView;
    if (scroll.documentView == control) [scroll removeFromSuperview];
    [control removeFromSuperview];
    [_segmentHosts[token] removeFromSuperview];
    [_segmentHosts removeObjectForKey:token];
    [_segmentControls removeObjectForKey:token];
}

- (void)removeAllSegmentControls {
    for (NSString *token in _segmentControls.allKeys) [self removeSegmentControl:token];
}

- (BOOL)syncSegments:(NSDictionary *)data {
    if (!_segmentControls) _segmentControls = [NSMutableDictionary dictionary];
    if (!_segmentHosts) _segmentHosts = [NSMutableDictionary dictionary];
    NSString *token = data[@"token"];
    if (![token isKindOfClass:NSString.class] || !token.length) {
        [self removeAllSegmentControls];
        return NO;
    }
    NSArray *labels = data[@"labels"];
    NSView *parent = _window.contentView;
    CGFloat width = floor([data[@"width"] doubleValue]), height = [data[@"height"] doubleValue];
    NSInteger index = [data[@"selected"] integerValue];
    if (!parent || ![labels isKindOfClass:NSArray.class] || !labels.count ||
        index < -1 || index >= (NSInteger)labels.count || width < 1 || height < 1) {
        [self removeSegmentControl:token];
        return NO;
    }
    for (id label in labels) if (![label isKindOfClass:NSString.class]) return NO;
    // AppKit already blocks interaction behind an attached sheet. Keep all slots mounted.
    NSSegmentedControl *control = _segmentControls[token];
    BOOL changed = !control || control.selectedSegment != index || control.segmentCount != (NSInteger)labels.count;
    control = [self updateSwitch:control labels:labels identifier:token selected:index];
    _segmentControls[token] = control;
    NSArray *disabled = data[@"disabled"];
    NSArray *hints = data[@"hints"];
    for (NSInteger i = 0; i < control.segmentCount; ++i) {
        BOOL enabled = i >= (NSInteger)disabled.count || ![disabled[i] boolValue];
        if ([control isEnabledForSegment:i] != enabled) [control setEnabled:enabled forSegment:i];
        NSString *hint = i < (NSInteger)hints.count ? hints[i] : nil;
        [control setToolTip:hint.length ? hint : nil forSegment:i];
    }
    [control setAccessibilityLabel:data[@"label"]];
    control.segmentDistribution = NSSegmentDistributionFit;
    [control sizeToFit];
    NSSize size = control.frame.size;
    if ([data[@"measure"] boolValue]) {
        emitOps([NSString stringWithFormat:@"segmentSize:%@:%.0f:%.0f",token,ceil(size.width),ceil(size.height)]);
    }
    BOOL fill = [data[@"fullWidth"] boolValue];
    if (fill && width >= size.width) {
        control.segmentDistribution = NSSegmentDistributionFill;
        size.width = width;
    }
    CGFloat x = round([data[@"x"] doubleValue]);
    CGFloat midY = [data[@"y"] doubleValue] + height / 2;
    if (!parent.flipped) midY = NSHeight(parent.bounds) - midY;
    CGFloat y = round(midY - size.height/2);
    NSScrollView *scroll = control.enclosingScrollView;
    if (scroll.documentView != control) scroll = nil;
    NSView *host = _segmentHosts[token];
    if (host && (size.width > width || !hasNativeGlass(_glass))) {
        [control removeFromSuperview];
        [host removeFromSuperview];
        [_segmentHosts removeObjectForKey:token];
        host = nil;
    }
    if (size.width <= width) {
        if (scroll) {
            scroll.documentView = nil;
            [scroll removeFromSuperview];
        }
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 260000
        if (@available(macOS 26,*)) {
            if (hasNativeGlass(_glass)) {
                NSRect frame = NSMakeRect(x,y,size.width,size.height);
                if (!host) {
                    [control removeFromSuperview];
                    NSGlassEffectView *glass = [[NSGlassEffectView alloc] initWithFrame:frame];
                    glass.wantsLayer = YES;
                    glass.layer.masksToBounds = YES;
                    glass.layer.backgroundColor = NSColor.clearColor.CGColor;
                    glass.contentView = control;
                    host = glass;
                    _segmentHosts[token] = host;
                    [parent addSubview:host positioned:NSWindowAbove relativeTo:nil];
                }
                CGFloat radius = floor(size.height / 2.0);
                NSGlassEffectView *glass = (NSGlassEffectView *)host;
                glass.cornerRadius = radius;
                glass.layer.cornerRadius = radius;
                host.frame = frame;
                control.frame = NSMakeRect(0,0,size.width,size.height);
                return YES;
            }
        }
#endif
        control.frame = NSMakeRect(x,y,size.width,size.height);
        if (!control.superview) [parent addSubview:control positioned:NSWindowAbove relativeTo:nil];
    } else {
        // Preserve all labels and native hit targets even in a narrow inspector.
        if (!scroll) {
            scroll = [NSScrollView new];
            scroll.drawsBackground = NO;
            scroll.borderType = NSNoBorder;
            scroll.scrollerStyle = NSScrollerStyleOverlay;
            scroll.hasHorizontalScroller = YES;
            scroll.autohidesScrollers = YES;
            [control removeFromSuperview];
            scroll.documentView = control;
            [parent addSubview:scroll positioned:NSWindowAbove relativeTo:nil];
            changed = YES;
        }
        scroll.frame = NSMakeRect(x,y,width,size.height);
        control.segmentDistribution = NSSegmentDistributionFillEqually;
        [control sizeToFit];
        size.width = MAX(size.width,NSWidth(control.frame));
        control.frame = NSMakeRect(0,0,size.width,size.height);
        if (changed && index >= 0) {
            CGFloat step = size.width / control.segmentCount;
            NSRect segment = NSMakeRect(index * step,0,step,size.height);
            [control scrollRectToVisible:segment];
        }
    }
    return YES;
}
