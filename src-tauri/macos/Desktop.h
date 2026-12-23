// System panels and print operations have app scope, never attach to scrolling DOM.
- (void)openFonts {
    NSFontManager *manager = NSFontManager.sharedFontManager;
    if (manager.target != self) {
        _oldFontTarget = manager.target;
        _oldFontAction = manager.action;
    }
    manager.target = self;
    manager.action = @selector(changeFont:);
    if (!_font) _font = [NSFont monospacedSystemFontOfSize:13 weight:NSFontWeightRegular];
    [manager setSelectedFont:_font isMultiple:NO];
    NSFontPanel *panel = [manager fontPanel:YES];
    [NSNotificationCenter.defaultCenter removeObserver:self name:NSWindowWillCloseNotification object:panel];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(closeFonts:) name:NSWindowWillCloseNotification object:panel];
    [manager orderFrontFontPanel:nil];
}
- (void)closeFonts:(NSNotification *)note {
    NSFontManager *manager = NSFontManager.sharedFontManager;
    if (manager.target == self) {
        manager.target = _oldFontTarget;
        manager.action = _oldFontAction;
    }
}
- (void)changeFont:(NSFontManager *)manager {
    NSFont *font = [manager convertFont:_font];
    if (!font.familyName.length || !font.isFixedPitch) { NSBeep(); return; }
    _font = font;
    emitOps([NSString stringWithFormat:@"font:%.0f:%@",font.pointSize,font.familyName]);
}
- (void)openColors {
    NSColorPanel *panel = NSColorPanel.sharedColorPanel;
    [panel setTarget:self];
    [panel setAction:@selector(selectionColor:)];
    [panel makeKeyAndOrderFront:nil];
}
- (void)selectionColor:(NSColorPanel *)sender {
    NSColor *color = [sender.color colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    if (color) emitOps([NSString stringWithFormat:@"color:%02lx%02lx%02lx",lround(color.redComponent*255),
        lround(color.greenComponent*255),lround(color.blueComponent*255)]);
}
- (BOOL)printSnapshot:(NSDictionary *)data {
    NSString *text = data[@"text"];
    if (!text.length || _window.attachedSheet || NSPrintOperation.currentOperation) return NO;
    NSPrintInfo *info = NSPrintInfo.sharedPrintInfo.copy;
    info.horizontalPagination = NSPrintingPaginationModeFit;
    info.verticalPagination = NSPrintingPaginationModeAutomatic;
    info.verticallyCentered = NO;
    CGFloat width = MAX(100,info.paperSize.width - info.leftMargin - info.rightMargin);
    NSTextView *view = [[NSTextView alloc] initWithFrame:NSMakeRect(0,0,width,1)];
    view.verticallyResizable = YES;
    view.horizontallyResizable = NO;
    view.maxSize = NSMakeSize(width,CGFLOAT_MAX);
    view.string = text;
    [view.layoutManager ensureLayoutForTextContainer:view.textContainer];
    [view setFrameSize:NSMakeSize(width,ceil(NSHeight([view.layoutManager usedRectForTextContainer:view.textContainer]))+8)];
    NSPrintOperation *op = [NSPrintOperation printOperationWithView:view printInfo:info];
    op.jobTitle = data[@"title"] ?: @"Ops Workbench";
    [op runOperationModalForWindow:_window delegate:nil didRunSelector:NULL contextInfo:NULL];
    return YES;
}
// A service input is untrusted text. Only open a user-editable search; never execute it.
- (void)inspectText:(NSPasteboard *)board userData:(NSString *)userData error:(NSString **)error {
    NSString *text = [board stringForType:NSPasteboardTypeString];
    if (!text.length || text.length > 8192 || !_ready || _window.attachedSheet) {
        if (error) *error = _zh ? @"工作台未就绪或所选文本过长" : @"Workbench unavailable or selection too long";
        return;
    }
    emitOps(@"show");
    emitOps([@"inspect:" stringByAppendingString:text]);
}
