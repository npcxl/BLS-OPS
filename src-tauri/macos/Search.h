// A click changes the selection without moving keyboard input out of the search field.
@interface OpsSearchTable : NSTableView
@end
@implementation OpsSearchTable
- (BOOL)acceptsFirstResponder { return NO; }
@end

// One shared geometry for the icon, text baseline and trailing category.
// Reusable views avoid allocating labels while navigating large catalogs.
@interface OpsSearchCell : NSTableCellView
@property BOOL category;
@end
@implementation OpsSearchCell
- (void)layout {
    [super layout];
    CGFloat w = NSWidth(self.bounds), h = NSHeight(self.bounds);
    CGFloat left = self.category ? 0 : 42;
    CGFloat height = ceil(self.textField.intrinsicContentSize.height);
    self.textField.frame = NSMakeRect(left, floor((h-height)/2), MAX(0,w-left-12),height);
    self.imageView.frame = NSMakeRect(13,floor((h-18)/2),18,18);
}
@end
@interface OpsSearchRow : NSTableRowView
@end
@implementation OpsSearchRow
- (void)drawSelectionInRect:(NSRect)dirty {
    if (self.selectionHighlightStyle == NSTableViewSelectionHighlightStyleNone) return;
    [[NSColor.controlAccentColor colorWithAlphaComponent:0.16] setFill];
    [[NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds,1,1) xRadius:9 yRadius:9] fill];
}
- (NSBackgroundStyle)interiorBackgroundStyle { return NSBackgroundStyleNormal; }
@end
static NSString *resultIcon(NSString *key) {
    NSDictionary *icons = @{@"connect":@"terminal", @"recent":@"clock", @"monitor":@"waveform.path.ecg",
        @"logs":@"doc.text",@"service":@"server.rack",@"db":@"cylinder",@"open":@"house",
        @"chat":@"bubble.left.and.bubble.right",@"job":@"clock.arrow.circlepath",@"task":@"checklist",
        @"tab":@"rectangle.on.rectangle",@"manage":@"key",@"settings":@"gearshape"};
    if ([key isEqual:@"work-new-task"]) return @"square.and.pencil";
    if ([key isEqual:@"work-security"]) return @"shield.lefthalf.filled";
    if ([key isEqual:@"work-automations"]) return @"clock.arrow.circlepath";
    return icons[[key componentsSeparatedByString:@"-"].firstObject] ?: @"bubble.left";
}
