// Register only this chord with the WindowServer. No global event tap or keyboard monitoring.
#import <Carbon/Carbon.h>
static EventHotKeyRef opsKey;
static EventHandlerRef opsHandler;
static OSStatus opsGlobalHotKey(EventHandlerCallRef next, EventRef event, void *context) {
    EventHotKeyID key;
    if (GetEventParameter(event,kEventParamDirectObject,typeEventHotKeyID,NULL,sizeof(key),NULL,&key) ||
        key.signature != 'BLSO' || key.id != 1) return eventNotHandledErr;
    emitOps(@"globalSearch");
    return noErr;
}
static void opsStopShortcut(void) {
    if (opsKey) UnregisterEventHotKey(opsKey);
    if (opsHandler) RemoveEventHandler(opsHandler);
    opsKey = NULL; opsHandler = NULL;
}
static BOOL opsStartShortcut(void) {
    if (opsKey) return YES;
    EventTypeSpec event = { kEventClassKeyboard,kEventHotKeyPressed };
    EventHotKeyID key = { 'BLSO',1 };
    if (InstallApplicationEventHandler(opsGlobalHotKey,1,&event,NULL,&opsHandler) ||
        RegisterEventHotKey(kVK_ANSI_K,controlKey|optionKey|cmdKey,key,GetApplicationEventTarget(),0,&opsKey)) {
        opsStopShortcut();
        return NO;
    }
    return YES;
}
