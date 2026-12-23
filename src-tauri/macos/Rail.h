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
    if (!items.count) { self.hidden = YES; return NO; }
    if (@available(macOS 11,*)) {
        NSMutableArray *images = [NSMutableArray array];
        for (NSDictionary *row in items) {
            NSString *name = row[@"symbol"];
            NSImage *image = [row[@"active"] boolValue] ? symbol([name stringByAppendingString:@".fill"], row[@"label"]) : nil;
            if (!image) image = symbol(name,row[@"label"]);
            if (!image) image = symbol(row[@"fallback"],row[@"label"]);
            if (!image) { self.hidden = YES; return NO; }
            NSImageSymbolConfiguration *config = [NSImageSymbolConfiguration configurationWithPointSize:18 weight:NSFontWeightRegular];
            [images addObject:[image imageWithSymbolConfiguration:config] ?: image];
        }
        BOOL animate = !self.hidden && !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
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
            if (!glass) base.layer.backgroundColor = [NSColor.controlAccentColor colorWithAlphaComponent:0.15].CGColor;
            [self addSubview:_selection positioned:NSWindowBelow relativeTo:nil];
            animate = NO;
        }
        BOOL found = NO;
        _hover.hidden = YES;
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
                [picture setAccessibilityElement:NO];
                [self addSubview:picture];
                _pictures[key] = picture;
            }
            CGFloat x = [row[@"x"] doubleValue], y = [row[@"y"] doubleValue];
            BOOL active = [row[@"active"] boolValue];
            NSRect cell = NSMakeRect(x-19,y-19,38,38);
            if (active) {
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
            picture.contentTintColor = active ? NSColor.controlAccentColor :
                ([row[@"hover"] boolValue] ? NSColor.labelColor : NSColor.secondaryLabelColor);
            picture.frame = cell;
            picture.wantsLayer = YES;
            BOOL down = [row[@"pressed"] boolValue];
            CGFloat scale = down && animate ? 0.92 : 1;
            picture.layer.sublayerTransform = CATransform3DMakeScale(scale,scale,1);
            picture.alphaValue = down ? 0.64 : 1;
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
