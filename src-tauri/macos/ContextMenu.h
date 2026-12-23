// Included inside the OpsShell implementation. Keep submenu actions on the same target.
- (NSMenu *)popupItems:(NSArray *)rows {
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    for (NSDictionary *r in rows) {
        if ([r[@"separator"] boolValue]) { [menu addItem:NSMenuItem.separatorItem]; continue; }
        NSString *title = [r[@"title"] isKindOfClass:NSString.class] ? r[@"title"] : @"";
        NSMenuItem *i = [self item:[@"context:" stringByAppendingString:r[@"id"]] label:title];
        BOOL disabled = [r[@"disabled"] boolValue];
        BOOL danger = [r[@"danger"] boolValue];
        i.enabled = !disabled;
        i.toolTip = r[@"reason"];
        if ([r[@"subtitle"] length]) {
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 140400
            if (@available(macOS 14.4,*)) i.subtitle = r[@"subtitle"];
            else
#endif
                i.title = [NSString stringWithFormat:@"%@ — %@", i.title, r[@"subtitle"]];
        }
        if ([r[@"symbol"] length]) i.image = symbol(r[@"symbol"], i.title);

        i.state = [r[@"checked"] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
        if (danger && title.length) {
            NSColor *color = disabled ? NSColor.tertiaryLabelColor : NSColor.systemRedColor;
            NSDictionary *attrs = @{
                NSForegroundColorAttributeName: color,
                NSFontAttributeName: [NSFont menuFontOfSize:0],
            };
            i.attributedTitle = [[NSAttributedString alloc] initWithString:title attributes:attrs];
        }
        if ([r[@"children"] count]) i.submenu = [self popupItems:r[@"children"]];
        [menu addItem:i];
    }
    return menu;
}
