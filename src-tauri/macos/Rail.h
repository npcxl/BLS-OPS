// The existing DOM owns layout, focus, accessibility, pointer routing and business state.
// The drawing view never takes a hit or participates in the keyboard focus loop.
@interface OpsRail : NSView
@property(strong) NSMutableDictionary<NSString *,NSImageView *> *pictures;
@property(strong) NSView *selection;
@property(strong) NSView *hover;
@property BOOL glass;
- (BOOL)render:(NSArray *)items glass:(BOOL)glass;
@end

@implementation OpsRail
- (NSView *)hitTest:(NSPoint)point { return nil; }
- (BOOL)isFlipped { return YES; }
- (BOOL)isAccessibilityElement { return NO; }
- (BOOL)render:(NSArray *)items glass:(BOOL)glass {
    BOOL focused = self.window.isKeyWindow && NSApp.active;
    NSColor *tint = focused ? NSColor.controlAccentColor : NSColor.secondaryLabelColor;
    if (!items.count) { self.hidden = YES; return NO; }
    if (@available(macOS 11,*)) {
        BOOL animate = !self.hidden && !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
        NSMutableArray *images = [NSMutableArray array];
        for (NSDictionary *row in items) {
            NSString *name = row[@"symbol"];
            NSImage *image = [row[@"active"] boolValue] ? symbol([name stringByAppendingString:@".fill"], row[@"label"]) : nil;
            if (!image) image = symbol(name,row[@"label"]);
            if (!image) image = symbol(row[@"fallback"],row[@"label"]);
            if (!image) { self.hidden = YES; return NO; }
            // Keep the cell fixed and let NSImageView center a smaller symbol.
            // Transforming its backing layer can also move the drawing origin.
            CGFloat baseSize = [name isEqual:@"sidebar.left"] ? 16 : 18;
            CGFloat size = animate && [row[@"pressed"] boolValue] ? baseSize * 0.92 : baseSize;
            NSImageSymbolConfiguration *config = [NSImageSymbolConfiguration configurationWithPointSize:size weight:NSFontWeightRegular];
            [images addObject:[image imageWithSymbolConfiguration:config] ?: image];
        }
        if (!_pictures) {
            _pictures = [NSMutableDictionary dictionary];
            _hover = [NSView new];
            _hover.wantsLayer = YES;
            _hover.layer.cornerRadius = 11;
            [self addSubview:_hover];
        }
        if (!_selection || _glass != glass) {
            [_selection removeFromSuperview];
            _glass = glass;
            NSView *base = [[NSView alloc] initWithFrame:NSMakeRect(0,0,38,38)];
            _selection = material(base,12,glass);

            [self addSubview:_selection positioned:NSWindowBelow relativeTo:nil];
            animate = NO;
        }
        BOOL found = NO;
        _hover.hidden = YES;
        if (!glass) _selection.layer.backgroundColor = [tint colorWithAlphaComponent:0.15].CGColor;
        _selection.alphaValue = focused ? 1 : 0.65;
        _hover.layer.backgroundColor = [NSColor.labelColor colorWithAlphaComponent:0.055].CGColor;
        NSMutableSet *unused = [NSMutableSet setWithArray:_pictures.allKeys];
        for (NSUInteger n=0; n<items.count; n++) {
            NSDictionary *row = items[n];
            NSString *key = row[@"symbol"];
            [unused removeObject:key];
            NSImageView *picture = _pictures[key];
            if (!picture) {
                picture = [NSImageView new];
                picture.imageScaling = NSImageScaleNone;
                picture.imageAlignment = NSImageAlignCenter;
                [picture setAccessibilityElement:NO];
                [self addSubview:picture];
                _pictures[key] = picture;
            }
            CGFloat x = [row[@"x"] doubleValue], y = [row[@"y"] doubleValue];
            BOOL active = [row[@"active"] boolValue];
            NSRect cell = NSMakeRect(x-19,y-19,38,38);
            picture.hidden = [row[@"obscured"] boolValue];
            BOOL dimmed = [row[@"dimmed"] boolValue];
            if (picture.hidden) continue;
            if (active) {
                if (dimmed) _selection.alphaValue *= 0.45;
                found = YES;
                if (!NSEqualRects(_selection.frame,cell)) {
                    if (animate && !_selection.hidden) {
                        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
                            context.duration = 0.19;
                            context.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseInEaseOut];
                            self.selection.animator.frame = cell;
                        } completionHandler:nil];
                    } else _selection.frame = cell;
                }
            } else if ([row[@"hover"] boolValue]) {
                _hover.frame = cell;
                _hover.hidden = NO;
            }
            picture.image = images[n];
            picture.contentTintColor = active ? tint :
                ([row[@"hover"] boolValue] ? NSColor.labelColor : NSColor.secondaryLabelColor);
            picture.frame = cell;
            BOOL down = [row[@"pressed"] boolValue];
            picture.alphaValue = dimmed ? 0.45 : (down ? 0.64 : 1);
        }
        for (NSString *key in unused) { [_pictures[key] removeFromSuperview]; [_pictures removeObjectForKey:key]; }
        _selection.hidden = !found;
        self.hidden = NO;
        return YES;
    }
    self.hidden = YES;
    return NO;
}
@end
