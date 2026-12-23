- (void)openSearch:(NSDictionary *)data {
    if (_panel && [_searchToken isEqual:data[@"token"]]) { [_panel makeKeyAndOrderFront:nil]; return; }
    if (_panel) [self closeSearch];
    _searchToken = data[@"token"];
    _revision = 0;
    _waiting = _pendingEnter = NO;
    _catalog = data[@"rows"];
    _previous = _window.firstResponder;
    _globalPalette = [data[@"global"] boolValue];
    NSScreen *target = _window.screen ?: NSScreen.mainScreen;
    if (_globalPalette) for (NSScreen *candidate in NSScreen.screens)
        if (NSPointInRect(NSEvent.mouseLocation,candidate.frame)) target = candidate;
    NSRect screen = target.visibleFrame;
    CGFloat w = MIN(670,NSWidth(screen)-36), h = MIN(448,NSHeight(screen)-60);
    NSRect frame = NSMakeRect(NSMidX(_window.frame)-w/2, NSMidY(_window.frame)-h/2+58,w,h);
    if (_globalPalette) frame.origin = NSMakePoint(NSMidX(screen)-w/2,NSMidY(screen)-h/2+58);
    frame.origin.x = MIN(MAX(frame.origin.x,NSMinX(screen)),NSMaxX(screen)-w);
    frame.origin.y = MIN(MAX(frame.origin.y,NSMinY(screen)),NSMaxY(screen)-h);
    _panel = [[OpsPanel alloc] initWithContentRect:frame styleMask:(_globalPalette ? NSWindowStyleMaskNonactivatingPanel : NSWindowStyleMaskBorderless) backing:NSBackingStoreBuffered defer:NO];
    _panel.delegate = self;
    _panel.releasedWhenClosed = NO;
    _panel.opaque = NO;
    _panel.backgroundColor = NSColor.clearColor;
    _panel.appearance = _window.appearance;
    NSView *content = [[NSView alloc] initWithFrame:NSMakeRect(0,0,w,h)];
    _field = [[NSSearchField alloc] initWithFrame:NSMakeRect(14,0,w-28,34)];
    if (@available(macOS 11,*)) _field.controlSize = NSControlSizeLarge;
    _field.placeholderString = _zh ? @"搜索服务器、任务、文件与操作" : @"Search servers, tasks, files and actions";
    _field.delegate = self;
    // Preserve the native search cell's icon, cancel button and text insets.
    CGFloat fieldHeight = ceil(_field.intrinsicContentSize.height);
    _field.frame = NSMakeRect(14,h-floor((64+fieldHeight)/2),w-28,fieldHeight);
    [content addSubview:_field];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(10,44,w-20,h-108)];
    scroll.drawsBackground = NO;
    scroll.hasVerticalScroller = YES;
    scroll.autohidesScrollers = YES;
    _table = [[OpsSearchTable alloc] initWithFrame:scroll.contentView.bounds];
    if (@available(macOS 11,*)) _table.style = NSTableViewStyleFullWidth;
    _table.headerView = nil;
    _table.backgroundColor = NSColor.clearColor;
    _table.intercellSpacing = NSZeroSize;
    _table.rowHeight = 38;
    _table.columnAutoresizingStyle = NSTableViewFirstColumnOnlyAutoresizingStyle;
    _table.selectionHighlightStyle = NSTableViewSelectionHighlightStyleRegular;
    _table.delegate = self;
    _table.dataSource = self;
    _table.target = self;
    _table.doubleAction = @selector(openRow:);
    CGFloat categoryWidth = MIN(150, floor(w*0.26));
    for (NSString *key in @[@"title",@"category"]) {
        BOOL title = [key isEqual:@"title"];
        NSTableColumn *col = [[NSTableColumn alloc] initWithIdentifier:key];
        col.resizingMask = title ? NSTableColumnAutoresizingMask : NSTableColumnNoResizing;
        col.width = title ? scroll.contentSize.width-categoryWidth : categoryWidth;
        [_table addTableColumn:col];
    }
    scroll.documentView = _table;
    [_table sizeLastColumnToFit];
    [content addSubview:scroll];
    _emptyLabel = [NSTextField labelWithString:_zh ? @"没有匹配的结果" : @"No matching results"];
    _emptyLabel.textColor = NSColor.secondaryLabelColor;
    _emptyLabel.alignment = NSTextAlignmentCenter;
    _emptyLabel.frame = NSMakeRect(16,NSMidY(scroll.frame)-10,w-32,20);
    [content addSubview:_emptyLabel];
    NSBox *rule = [[NSBox alloc] initWithFrame:NSMakeRect(18,38,w-36,1)];
    rule.boxType = NSBoxSeparator;
    [content addSubview:rule];
    _countLabel = [NSTextField labelWithString:@""];
    NSTextField *hint = [NSTextField labelWithString:_zh ? @"↑ ↓  选择      ↩  打开      Esc  关闭" : @"↑ ↓  Select      ↩  Open      Esc  Dismiss"];
    for (NSTextField *label in @[_countLabel,hint]) {
        label.font = [NSFont systemFontOfSize:12];
        label.textColor = NSColor.secondaryLabelColor;
        [content addSubview:label];
    }
    _countLabel.frame = NSMakeRect(22,11,145,17);
    hint.alignment = NSTextAlignmentRight;
    hint.frame = NSMakeRect(164,11,w-186,17);
    _panel.contentView = material(content,20,_glass);
    [_panel invalidateShadow];
    if (_globalPalette) {
        _panel.collectionBehavior = NSWindowCollectionBehaviorMoveToActiveSpace | NSWindowCollectionBehaviorFullScreenAuxiliary;
        _panel.hidesOnDeactivate = NO;
        _panel.level = NSPopUpMenuWindowLevel;
    } else [_window addChildWindow:_panel ordered:NSWindowAbove];
    [_panel makeKeyAndOrderFront:nil];
    [_panel makeFirstResponder:_field];
    [self filter];
    if ([data[@"query"] length]) {
        _field.stringValue = data[@"query"];
        [self controlTextDidChange:[NSNotification notificationWithName:NSControlTextDidChangeNotification object:_field]];
    }
}
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table { return _results.count; }
- (NSTableRowView *)tableView:(NSTableView *)table rowViewForRow:(NSInteger)row {
    OpsRoundedRowView *view = [table makeViewWithIdentifier:@"opsSearchRow" owner:self];
    if (!view) {
        view = [OpsRoundedRowView new];
        view.identifier = @"opsSearchRow";
    }
    return view;
}
- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    OpsSearchCell *cell = [table makeViewWithIdentifier:column.identifier owner:self];
    if (!cell) {
        cell = [OpsSearchCell new];
        cell.identifier = column.identifier;
        cell.category = [column.identifier isEqual:@"category"];
        NSTextField *text = [NSTextField labelWithString:@""];
        text.lineBreakMode = NSLineBreakByTruncatingTail;
        text.maximumNumberOfLines = 1;
        text.alignment = cell.category ? NSTextAlignmentRight : NSTextAlignmentLeft;
        text.textColor = cell.category ? NSColor.secondaryLabelColor : NSColor.labelColor;
        text.font = [NSFont systemFontOfSize:cell.category ? 12 : 14];
        [cell addSubview:text];
        cell.textField = text;
        if (!cell.category) {
            NSImageView *icon = [NSImageView new];
            icon.contentTintColor = NSColor.secondaryLabelColor;
            [cell addSubview:icon];
            cell.imageView = icon;
        }
    }
    NSDictionary *data = _results[row];
    cell.textField.stringValue = data[column.identifier] ?: @"";
    cell.toolTip = cell.textField.stringValue;
    if (!cell.category) cell.imageView.image = symbol(resultIcon(data[@"id"]),nil) ?: symbol(@"doc",nil);
    cell.needsLayout = YES;
    return cell;
}
- (void)filter {
    NSString *query = [_field.stringValue.lowercaseString stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
    NSMutableArray *top = [NSMutableArray array], *rest = [NSMutableArray array];
    for (NSDictionary *row in _catalog) {
        NSString *text = row[@"match"];
        if ([row[@"matched"] boolValue] || !query.length || [text containsString:query]) {
            if ([_recent containsObject:row[@"id"]] || (query.length && [text hasPrefix:query])) [top addObject:row];
            else [rest addObject:row];
        } else {
            NSUInteger i=0;
            for (NSUInteger j=0;j<text.length && i<query.length;j++)
                if ([text characterAtIndex:j]==[query characterAtIndex:i]) i++;
            if (i==query.length) [rest addObject:row];
        }
    }
    [top sortWithOptions:NSSortStable usingComparator:^NSComparisonResult(NSDictionary *a, NSDictionary *b) {
        NSUInteger x = [self.recent indexOfObject:a[@"id"]], y = [self.recent indexOfObject:b[@"id"]];
        if (x == y) return NSOrderedSame;
        if (x == NSNotFound) return NSOrderedDescending;
        if (y == NSNotFound) return NSOrderedAscending;
        return x < y ? NSOrderedAscending : NSOrderedDescending;
    }];
    [top addObjectsFromArray:rest];
    _results = top;
    _emptyLabel.hidden = top.count > 0;
    _countLabel.stringValue = [NSString stringWithFormat:_zh ? @"%ld 项结果" : (top.count == 1 ? @"%ld result" : @"%ld results"),(long)top.count];
    [_table reloadData];
    if (top.count) {
        [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:0] byExtendingSelection:NO];
        [_table scrollRowToVisible:0];
    }
}
- (void)controlTextDidChange:(NSNotification *)notification {
    if (!_panel || (notification.object && notification.object != _field)) return;
    _pendingEnter = NO;
    _waiting = YES;
    _revision++;
    emitOps([NSString stringWithFormat:@"query:%@:%lu:%@",_searchToken,(unsigned long)_revision,_field.stringValue]);
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)textView doCommandBySelector:(SEL)sel {
    if (textView.hasMarkedText || control != _field || [(NSTextView *)_field.currentEditor hasMarkedText]) return NO;
    if (sel == @selector(cancelOperation:)) { [self closeSearch]; return YES; }
    if (sel == @selector(insertNewline:)) { if (_waiting) _pendingEnter = YES; else [self choose]; return YES; }
    if (sel != @selector(moveUp:) && sel != @selector(moveDown:)) return NO;
    NSInteger row = MAX(0,MIN((NSInteger)_results.count-1,_table.selectedRow+(sel==@selector(moveUp:)?-1:1)));
    if (_results.count) {
        [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:row] byExtendingSelection:NO];
        [_table scrollRowToVisible:row];
    }
    return YES;
}
- (void)openRow:(NSTableView *)table {
    if (table == _table && table.clickedRow >= 0 && table.clickedRow == table.selectedRow) [self choose];
}
- (void)choose {
    if (!_panel || _waiting || [(NSTextView *)_field.currentEditor hasMarkedText]) return;
    NSInteger index = _table.selectedRow;
    if (index<0 || index>=_results.count) return;
    NSString *key = _results[index][@"id"];
    [_recent removeObject:key];
    [_recent insertObject:key atIndex:0];
    if (_recent.count>15) [_recent removeLastObject];
    if (_globalPalette) emitOps(@"show");
    emitOps([NSString stringWithFormat:@"pick:%@:%@",_searchToken,key]);
    _searchToken = nil;
    [self closeSearch];
}
- (void)closeSearch {
    if (!_panel) return;
    _panel.delegate = nil;
    if (_panel.parentWindow) [_panel.parentWindow removeChildWindow:_panel];
    [_panel orderOut:nil];
    _countLabel = nil; _emptyLabel = nil;
    _panel = nil; _table = nil; _field = nil; _catalog = nil; _results = nil;
    if (!_globalPalette && NSApp.active && (!NSApp.keyWindow || NSApp.keyWindow == _window)) {
        [_window makeKeyWindow];
        if (_previous) [_window makeFirstResponder:_previous];
    }
    if (_searchToken) emitOps([@"dismiss:" stringByAppendingString:_searchToken]);
    _searchToken = nil;
}
- (void)windowDidResignKey:(NSNotification *)note {
    if (note.object != _panel) return;
    NSPanel *panel = _panel;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self.panel != panel || panel.keyWindow || panel.attachedSheet) return;
        if (NSApp.active && [(NSTextView *)self.field.currentEditor hasMarkedText]) return;
        [self closeSearch];
    });
}
