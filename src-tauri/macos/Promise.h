// Keep the provider delegate alive until Finder finishes receiving the promise.
@interface OpsPromise : NSObject <NSFilePromiseProviderDelegate,NSDraggingSource>
@property(copy) NSString *name, *token;
@property(copy) void (^completion)(NSError *);
@end
static NSMutableDictionary<NSString *,OpsPromise *> *promises;
@implementation OpsPromise
- (NSDragOperation)draggingSession:(NSDraggingSession *)session sourceOperationMaskForDraggingContext:(NSDraggingContext)context {
    return context == NSDraggingContextOutsideApplication ? NSDragOperationCopy : NSDragOperationNone;
}
- (NSString *)filePromiseProvider:(NSFilePromiseProvider *)provider fileNameForType:(NSString *)type { return _name; }
- (NSOperationQueue *)operationQueueForFilePromiseProvider:(NSFilePromiseProvider *)provider { return NSOperationQueue.mainQueue; }
- (void)filePromiseProvider:(NSFilePromiseProvider *)p writePromiseToURL:(NSURL *)url completionHandler:(void (^)(NSError *))done {
    if (!url.isFileURL || _completion || !promises[_token]) {
        done([NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteUnknownError userInfo:nil]); return;
    }
    self.completion = done;
    emitOps([NSString stringWithFormat:@"drop:%@:%@",_token,url.path]);
}
- (void)finish:(BOOL)ok {
    [promises removeObjectForKey:_token];
    if (_completion) _completion(ok ? nil : [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteUnknownError userInfo:nil]);
    self.completion = nil;
    emitOps([@"dragEnd:" stringByAppendingString:_token]);
}
- (void)draggingSession:(NSDraggingSession *)s endedAtPoint:(NSPoint)p operation:(NSDragOperation)op {
    if (!op && !_completion) [self finish:NO];
    else dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 30*NSEC_PER_SEC),dispatch_get_main_queue(),^{
        if (promises[self.token] && !self.completion) [self finish:NO];
    });
}
@end
static NSEvent *dragEvent;
static id dragMonitor;
static BOOL beginPromise(NSWindow *window,NSDictionary *d) {
    NSString *name = d[@"name"];
    if (!name.length || [name containsString:@"/"] || [name containsString:@":"] || [name hasPrefix:@"."] ||
        dragEvent.window != window || !(NSEvent.pressedMouseButtons & 1) ||
        NSProcessInfo.processInfo.systemUptime - dragEvent.timestamp > 0.6) return NO;
    if (!promises) promises = [NSMutableDictionary dictionary];
    OpsPromise *source = [OpsPromise new];
    source.name = name;
    source.token = d[@"token"];
    promises[source.token] = source;
    NSFilePromiseProvider *provider = [[NSFilePromiseProvider alloc] initWithFileType:@"public.data" delegate:source];
    NSDraggingItem *item = [[NSDraggingItem alloc] initWithPasteboardWriter:provider];
    NSView *view = window.contentView;
    NSPoint point = [view convertPoint:dragEvent.locationInWindow fromView:nil];
    [item setDraggingFrame:NSMakeRect(point.x-16,point.y-16,32,32) contents:[NSWorkspace.sharedWorkspace iconForFileType:name.pathExtension]];
    [view beginDraggingSessionWithItems:@[item] event:dragEvent source:source];
    return YES;
}
