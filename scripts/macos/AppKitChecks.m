#import "Shell.m"
#include <assert.h>
static NSMutableArray *events;
static void record(const char *key) { [events addObject:[NSString stringWithUTF8String:key]]; }
int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
    [NSApp finishLaunching];
    events = [NSMutableArray new];
    sendAction = record;
    shell = [OpsShell new];
    shell.recent = [NSMutableArray array];
    shell.surfaces = [NSMutableDictionary dictionary];
    NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,980,620)
       styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskResizable | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable
       backing:NSBackingStoreBuffered defer:NO];
    shell.window = w;
    CGFloat initialHeight = NSHeight(w.frame);
    for (NSString *theme in @[@"light",@"dark",@"system"]) {
      for (NSNumber *mode in @[@YES,@NO]) {
        NSDictionary *state = @{@"kind":@"state",@"theme":theme,@"work":mode,@"glass":mode,@"language":@"zh-CN",@"languages":@[@[@"zh-CN",@"中文"],@[@"en",@"English"]],@"hasPanel":mode};
        assert(([shell update:state]));
        assert((w.toolbar && [w standardWindowButton:NSWindowCloseButton]));
        NSArray *expected = mode.boolValue
          ? @[@"mode", NSToolbarFlexibleSpaceItemIdentifier, @"search", @"pin", @"panel", @"history",
              NSToolbarSpaceItemIdentifier, @"theme", NSToolbarSpaceItemIdentifier, @"language"]
          : @[@"mode", NSToolbarFlexibleSpaceItemIdentifier, @"search", @"pin",
              NSToolbarSpaceItemIdentifier, @"theme", NSToolbarSpaceItemIdentifier, @"language"];
        assert([[w.toolbar.items valueForKey:@"itemIdentifier"] isEqual:expected]);
        [w.contentView.superview layoutSubtreeIfNeeded];
        NSView *search = w.toolbar.items[2].view;
        assert(NSMinX([search convertRect:search.bounds toView:nil]) > NSWidth(w.frame) / 2);
        assert(NSHeight(w.frame) <= initialHeight);
        for (NSToolbarItem *item in w.toolbar.items) {
          if ([item.itemIdentifier isEqual:@"theme"] || [item.itemIdentifier isEqual:@"language"]) {
            assert([item isKindOfClass:NSMenuToolbarItem.class]);
            NSMenuToolbarItem *dropdown = (NSMenuToolbarItem *)item;
            assert(dropdown.menu.numberOfItems >= 2 && dropdown.showsIndicator);
            assert(dropdown.menu.itemArray.firstObject.state == ([item.itemIdentifier isEqual:@"language"] || [theme isEqual:@"system"]));
          }
        }
        assert(([shell update:@{@"kind":@"frames",@"frames":@{@"tasks":@[@52,@0,@220,@480]}}]));
        assert((shell.surfaces.count==(shell.glass ? 1 : 0)));
        NSArray *buttons=@[@{@"symbol":@"house",@"fallback":@"house",@"label":@"Home",@"x":@26,@"y":@30,@"active":@YES},
          @{@"symbol":@"terminal",@"fallback":@"terminal",@"label":@"Terminal",@"x":@26,@"y":@72}];
        assert(([shell update:@{@"kind":@"rail",@"items":buttons}]));
        assert((shell.rail.pictures.count==2 && ![shell.rail hitTest:NSMakePoint(26,30)]));
        NSLog(@"%@ %@ toolbar=%ld, highlight=%@ %@, web height=%.0f",theme,mode,w.toolbar.items.count,shell.rail.selection.class, shell.rail.pictures[@"house"].image.name,NSHeight(w.contentView.bounds));
      }
    }
    NSMenu *menu=[shell popupItems:@[@{@"title":@"Open",@"id":@"one",@"disabled":@YES}]];
    assert((!menu.itemArray.firstObject.enabled));
    assert(([shell update:@{@"kind":@"search",@"rows":@[@{@"id":@"settings",@"title":@"设置",@"category":@"OPS",@"match":@"设置"}]}]));
    assert((shell.table.numberOfRows==1 && shell.table.selectedRow==0));
    assert(([shell control:shell.field textView:[NSTextView new] doCommandBySelector:@selector(cancelOperation:)]));
    assert((!shell.panel && [events.lastObject isEqual:@"dismiss"]));
    assert((![shell previewData:@{@"ext":@"pem",@"bytes":@""}]));
    NSArray *rows = @[
      @{@"id":@"one",@"title":@"A",@"category":@"OPS",@"match":@"a"},
      @{@"id":@"two",@"title":@"B",@"category":@"OPS",@"match":@"b"}
    ];
    assert(([shell update:@{@"kind":@"search",@"rows":rows}]));
    NSTextView *editor = [NSTextView new];
    assert([shell control:shell.field textView:editor doCommandBySelector:@selector(moveDown:)]);
    assert(shell.table.selectedRow == 1);
    assert([shell control:shell.field textView:editor doCommandBySelector:@selector(moveUp:)]);
    assert(shell.table.selectedRow == 0);
    NSString *selection = [@"pick:" stringByAppendingString:shell.results[0][@"id"]];
    assert([shell control:shell.field textView:editor doCommandBySelector:@selector(insertNewline:)]);
    assert(!shell.panel && [events containsObject:selection]);
    assert(([shell previewData:@{@"ext":@"txt",@"name":@"Test.txt",@"bytes":@"T1BT"}]));
    NSURL *cache = shell.cache;
    assert([NSFileManager.defaultManager fileExistsAtPath:cache.path]);
    [shell.preview close];
    assert(![NSFileManager.defaultManager fileExistsAtPath:cache.path]);
    NSLog(@"AppKit checks complete");
  }
}
