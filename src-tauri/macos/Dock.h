#import <objc/runtime.h>

// Leave Tao's NSApplicationDelegate, its identity, ivars and every existing method intact.
// Add the optional public selector only to the app-specific class, never a framework class.
static NSMenu *opsDockMenu(id delegate, SEL command, NSApplication *application) {
    if (!NSThread.isMainThread || !shell.ready) return nil;
    NSMenu *menu = [NSMenu new];
    for (NSString *key in @[@"ssh",@"new",@"security"]) {
        NSMenuItem *item = [shell item:key label:nil];
        item.enabled = !shell.window.attachedSheet;
        [menu addItem:item];
    }
    menu.autoenablesItems = NO;
    return menu;
}

static BOOL opsRegisterDock(id<NSApplicationDelegate> delegate) {
    if (!delegate || !NSThread.isMainThread) return NO;
    Class cls = object_getClass(delegate);
    if (cls == NSObject.class || cls == NSResponder.class ||
        [[NSBundle bundleForClass:cls].bundleIdentifier hasPrefix:@"com.apple."]) return NO;
    SEL action = @selector(applicationDockMenu:);
    Method existing = class_getInstanceMethod(cls, action);
    if (existing) return method_getImplementation(existing) == (IMP)opsDockMenu;
    struct objc_method_description desc = protocol_getMethodDescription(@protocol(NSApplicationDelegate),action,NO,YES);
    return desc.types && class_addMethod(cls, action, (IMP)opsDockMenu, desc.types);
}
