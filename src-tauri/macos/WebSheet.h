// A presentation-only WebKit document inside an AppKit sheet. The opener owns
// React, all callbacks and IPC. Only the UUID and layout metrics cross this bridge.
#import <objc/runtime.h>
@interface OpsWebSheet : NSObject <WKUIDelegate, WKNavigationDelegate, NSWindowDelegate>
@property(weak) WKWebView *opener;
@property(strong) id<WKUIDelegate> original;
@property(weak) NSWindow *parent;
@property(strong) NSPanel *panel;
@property(strong) WKWebView *content;
@property(strong) OpsShell *controls;
@property(strong) id clickMonitor;
@property(copy) NSString *token;
@property BOOL ended, presented;
@end

static char sheetOwnersKey, sheetControllerKey;

static OpsShell *opsDialogControls(NSWindow *window) {
    OpsWebSheet *host = objc_getAssociatedObject(window.attachedSheet, &sheetControllerKey);
    return host.controls;
}

@implementation OpsWebSheet
// Delegate ownership is borrowed only during one window.open call. Preserve
// the existing Tauri delegate for every other operation, including file dialogs.
- (BOOL)respondsToSelector:(SEL)selector {
    return [super respondsToSelector:selector] || [_original respondsToSelector:selector];
}
- (id)forwardingTargetForSelector:(SEL)selector {
    return [_original respondsToSelector:selector] ? _original : [super forwardingTargetForSelector:selector];
}
- (void)restore {
    if (_opener.UIDelegate == self) _opener.UIDelegate = _original;
    _original = nil;
}
- (void)notify:(NSString *)event {
    NSString *js = [NSString stringWithFormat:@"window.dispatchEvent(new Event('ops-sheet-%@-%@'))",event,_token];
    [_opener evaluateJavaScript:js completionHandler:nil];
}
- (void)finish {
    if (_ended) return;
    _ended = YES;
    [self restore];
    NSMutableDictionary *owners = objc_getAssociatedObject(_opener, &sheetOwnersKey);
    [owners removeObjectForKey:_token];
    [NSNotificationCenter.defaultCenter removeObserver:self];
    if (_clickMonitor) { [NSEvent removeMonitor:_clickMonitor]; _clickMonitor = nil; }
    if (_panel) objc_setAssociatedObject(_panel,&sheetControllerKey,nil,OBJC_ASSOCIATION_ASSIGN);
    _content.navigationDelegate = nil;
    _content.UIDelegate = nil;
    [_content stopLoading];
    [_panel orderOut:nil];
    _controls = nil;
    _content = nil;
    _panel = nil;
}
- (void)end {
    if (_ended) return;
    [self restore];
    if (_panel.attachedSheet) [_panel endSheet:_panel.attachedSheet returnCode:NSModalResponseCancel];
    if (_panel.sheetParent) [_panel.sheetParent endSheet:_panel];
    else [self finish];
}
- (void)parentClosing:(NSNotification *)notification { [self end]; }
- (BOOL)windowShouldClose:(NSWindow *)sender {
    [self notify:@"cancel"];
    return NO;
}
- (void)webViewDidClose:(WKWebView *)web {
    if (web == _content) {
        [self notify:@"closed"];
        [self end];
    }
}
- (void)webViewWebContentProcessDidTerminate:(WKWebView *)web {
    if (web == _content) {
        [self notify:@"closed"];
        [self end];
    }
}
- (void)webView:(WKWebView *)web runOpenPanelWithParameters:(WKOpenPanelParameters *)params
   initiatedByFrame:(WKFrameInfo *)frame completionHandler:(void (^)(NSArray<NSURL *> *))completion {
    if (web != _content) {
        if ([_original respondsToSelector:_cmd])
            [_original webView:web runOpenPanelWithParameters:params initiatedByFrame:frame completionHandler:completion];
        else completion(nil);
        return;
    }
    if (!frame.mainFrame || !_panel || _panel.attachedSheet) { completion(nil); return; }
    NSOpenPanel *panel = NSOpenPanel.openPanel;
    panel.allowsMultipleSelection = params.allowsMultipleSelection;
    panel.canChooseDirectories = params.allowsDirectories;
    panel.canChooseFiles = !params.allowsDirectories;
    [panel beginSheetModalForWindow:_panel completionHandler:^(NSModalResponse result) {
        completion(result == NSModalResponseOK ? panel.URLs : nil);
    }];
}
- (void)webView:(WKWebView *)web decidePolicyForNavigationAction:(WKNavigationAction *)action
 decisionHandler:(void (^)(WKNavigationActionPolicy))handler {
    // Keep the opener's initial empty document. No navigation to a new page
    // with access to the opener. Embedded local previews may use blob URLs.
    NSString *scheme = action.request.URL.scheme;
    BOOL preview = action.targetFrame && !action.targetFrame.mainFrame &&
        ([scheme isEqual:@"blob"] || [scheme isEqual:@"data"] ||
         [action.request.URL.absoluteString isEqual:@"about:srcdoc"]);
    handler(preview ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}
- (WKWebView *)webView:(WKWebView *)web createWebViewWithConfiguration:(WKWebViewConfiguration *)config
   forNavigationAction:(WKNavigationAction *)action windowFeatures:(WKWindowFeatures *)features {
    if (web != _opener || _ended) return nil;
    if (!action.sourceFrame.mainFrame || action.targetFrame ||
        ![action.request.URL.absoluteString isEqual:[@"about:blank#ops-" stringByAppendingString:_token]]) {
        if ([_original respondsToSelector:_cmd])
            return [_original webView:web createWebViewWithConfiguration:config forNavigationAction:action windowFeatures:features];
        return nil;
    }
    [self restore];
    if (_content || !_parent) return nil;
    _content = [[WKWebView alloc] initWithFrame:web.bounds configuration:config];
    _content.navigationDelegate = self;
    _content.UIDelegate = self;
    return _content;
}
- (void)open {
    _original = _opener.UIDelegate;
    _opener.UIDelegate = self;
    // The token is validated as a UUID. Never interpolate titles or user input.
    NSString *js = [NSString stringWithFormat:
        @"(()=>{const p=window.open('about:blank#ops-%@','_blank');"
         "return !!p && !window.dispatchEvent(new CustomEvent('ops-sheet-open-%@',{detail:p,cancelable:true}))})()",
        _token,_token];
    [_opener evaluateJavaScript:js completionHandler:^(NSNumber *ok, NSError *error) {
        [self restore];
        if (!self.ended && (error || !ok.boolValue || !self.content)) {
            [self notify:@"closed"];
            [self end];
        }
    }];
}
- (NSSize)sizeFor:(NSDictionary *)spec {
    // A small parent confirmation must not clip a larger detail sheet.
    NSWindow *owner = _parent;
    while (owner.sheetParent) owner = owner.sheetParent;
    NSRect available = owner.contentLayoutRect;
    CGFloat width = MIN(MAX(120,ceil([spec[@"width"] doubleValue])),MAX(120,NSWidth(available)-24));
    CGFloat height = MIN(MAX(48,ceil([spec[@"height"] doubleValue])),MAX(48,NSHeight(available)-32));
    return NSMakeSize(width,height);
}
- (BOOL)resize:(NSDictionary *)spec {
    if (!_presented || _ended || !_panel.sheetParent) return NO;
    NSSize size = [self sizeFor:spec];
    if (!NSEqualSizes(size, _content.bounds.size)) [_panel setContentSize:size];
    return YES;
}
- (BOOL)present:(NSDictionary *)spec {
    if (_ended || !_content || !_parent || _presented) return NO;
    NSSize size = [self sizeFor:spec];
    _panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,size.width,size.height)
        styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
    _panel.titleVisibility = NSWindowTitleHidden;
    _panel.title = spec[@"title"] ?: @"";
    _panel.tabbingMode = NSWindowTabbingModeDisallowed;
    _panel.releasedWhenClosed = NO;
    _panel.delegate = self;
    _panel.appearance = _parent.appearance;
    _panel.identifier = _token;
    _panel.contentView = _content;
    _panel.initialFirstResponder = _content;
    [_panel setContentSize:size];
    _controls = [OpsShell new];
    _controls.window = _panel;
    _controls.zh = shell.zh;
    _controls.glass = shell.glass;
    objc_setAssociatedObject(_panel,&sheetControllerKey,self,OBJC_ASSOCIATION_ASSIGN);
    _presented = YES;
    [_parent beginSheet:_panel completionHandler:^(NSModalResponse response) {
        [self finish];
    }];
    if ([spec[@"closeOnBackdrop"] boolValue]) {
        __weak OpsWebSheet *weak = self;
        _clickMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown handler:^NSEvent *(NSEvent *event) {
            OpsWebSheet *s = weak;
            if (s.panel && event.window == s.parent && !s.panel.attachedSheet && s.panel.sheetParent == s.parent &&
                NSPointInRect(event.locationInWindow, s.parent.contentView.frame)) {
                [s notify:@"cancel"];
                return nil;
            }
            return event;
        }];
    }
    [_panel makeFirstResponder:_content];
    return YES;
}
@end

bool ops_web_sheet(void *handle, const char *payload) {
    if (!handle || !payload || !NSThread.isMainThread) return false;
    WKWebView *web = (__bridge WKWebView *)handle;
    OpsWebSheet *host = nil;
    @try {
        NSDictionary *spec = [NSJSONSerialization JSONObjectWithData:
            [NSData dataWithBytesNoCopy:(void *)payload length:strlen(payload) freeWhenDone:NO] options:0 error:nil];
        NSString *token = spec[@"token"];
        if (![token isKindOfClass:NSString.class] || token.length!=36 || ![[NSUUID alloc] initWithUUIDString:token]) return false;
        NSMutableDictionary *owners = objc_getAssociatedObject(web,&sheetOwnersKey);
        host = owners[token];
        if ([spec[@"operation"] isEqual:@"close"]) { [host end]; return true; }
        if ([spec[@"operation"] isEqual:@"present"]) return [host present:spec];
        if ([spec[@"operation"] isEqual:@"resize"]) return [host resize:spec];
        if (![spec[@"operation"] isEqual:@"open"] || host || !web.window ||
            [web.UIDelegate isKindOfClass:OpsWebSheet.class]) return false;
        NSWindow *parent = web.window;
        while (opsDialogControls(parent)) parent = parent.attachedSheet;
        if (parent.attachedSheet) return false;
        host = [OpsWebSheet new];
        host.opener = web;
        host.parent = parent;
        host.token = token;
        if (!owners) {
            owners = [NSMutableDictionary dictionary];
            objc_setAssociatedObject(web,&sheetOwnersKey,owners,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        }
        owners[token] = host;
        [NSNotificationCenter.defaultCenter addObserver:host selector:@selector(parentClosing:)
            name:NSWindowWillCloseNotification object:parent];
        [host open];
        return true;
    } @catch (NSException *exception) {
        [host end];
        NSLog(@"OPS sheet: %@",exception.name);
        return false;
    }
}
