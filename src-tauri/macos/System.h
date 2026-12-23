#import <LocalAuthentication/LocalAuthentication.h>
#import <UserNotifications/UserNotifications.h>

// Only opaque, per-delivery identifiers cross the notification boundary.
@interface OpsNotifications : NSObject <UNUserNotificationCenterDelegate>
@property(strong) NSMutableDictionary<NSString *,NSString *> *tokens;
@end
@implementation OpsNotifications
- (instancetype)init {
    if ((self = [super init])) _tokens = [NSMutableDictionary dictionary];
    return self;
}
- (void)remove:(NSString *)key {
    NSArray *ids = key ? @[key] : _tokens.allKeys;
    [_tokens removeObjectsForKeys:ids];
    UNUserNotificationCenter *c = UNUserNotificationCenter.currentNotificationCenter;
    [c removePendingNotificationRequestsWithIdentifiers:ids];
    [c removeDeliveredNotificationsWithIdentifiers:ids];
}
- (void)send:(NSDictionary *)d {
    NSString *key = d[@"id"], *token = d[@"token"];
    _tokens[key] = token;
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    center.delegate = self;
    BOOL zh = [d[@"zh"] boolValue];
    UNNotificationActionOptions locked = UNNotificationActionOptionAuthenticationRequired;
    UNNotificationAction *deny = [UNNotificationAction actionWithIdentifier:@"deny" title:zh?@"拒绝执行":@"Deny" options:locked|UNNotificationActionOptionDestructive];
    UNNotificationAction *allow = [UNNotificationAction actionWithIdentifier:@"allow" title:zh?@"允许本次":@"Allow Once" options:locked];
    UNNotificationCategory *cat = [UNNotificationCategory categoryWithIdentifier:@"OPSApproval" actions:@[deny,allow] intentIdentifiers:@[] options:UNNotificationCategoryOptionCustomDismissAction];
    [center setNotificationCategories:[NSSet setWithObject:cat]];
    void (^fail)(void) = ^{
        if (![self.tokens[key] isEqual:token]) return;
        [self.tokens removeObjectForKey:key];
        emitOps([@"notice:fallback:" stringByAppendingString:token]);
    };
    [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert completionHandler:^(BOOL ok,NSError *e){
        dispatch_async(dispatch_get_main_queue(), ^{
            if (![self.tokens[key] isEqual:token]) return;
            if (!ok || e) { fail(); return; }
            UNMutableNotificationContent *content = [UNMutableNotificationContent new];
            content.title = d[@"title"];
            content.body = d[@"body"];
            content.userInfo = @{@"token":token};
            if ([d[@"approval"] boolValue]) content.categoryIdentifier = @"OPSApproval";
            UNNotificationRequest *req = [UNNotificationRequest requestWithIdentifier:key content:content trigger:nil];
            [center addNotificationRequest:req withCompletionHandler:^(NSError *err){
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (err) fail();
                    else if (!self.tokens[key]) [self remove:key];
                });
            }];
        });
    }];
}
- (void)userNotificationCenter:(UNUserNotificationCenter *)c willPresentNotification:(UNNotification *)note withCompletionHandler:(void (^)(UNNotificationPresentationOptions))done {
    if (@available(macOS 11,*)) done(UNNotificationPresentationOptionBanner);
    else done(UNNotificationPresentationOptionAlert);
}
- (void)userNotificationCenter:(UNUserNotificationCenter *)c didReceiveNotificationResponse:(UNNotificationResponse *)response withCompletionHandler:(void (^)(void))done {
    dispatch_async(dispatch_get_main_queue(), ^{
        UNNotificationRequest *req = response.notification.request;
        NSString *token = req.content.userInfo[@"token"];
        if ([self.tokens[req.identifier] isEqual:token]) {
            NSString *key = response.actionIdentifier;
            if ([key isEqual:UNNotificationDefaultActionIdentifier]) key = @"open";
            if ([@[@"open",@"deny",@"allow"] containsObject:key]) {
                [self.tokens removeObjectForKey:req.identifier];
                emitOps([NSString stringWithFormat:@"notice:%@:%@",key,token]);
            }
        }
        done();
    });
}
@end
static OpsNotifications *notifications;
static NSString *const protectionKey = @"OPSRequireOwnerForDanger";
static void verifyOwner(BOOL zh, void (^result)(BOOL)) {
    LAContext *ctx = [LAContext new];
    LAPolicy policy = LAPolicyDeviceOwnerAuthentication;
    if (@available(macOS 10.15,*)) {
        if ([ctx canEvaluatePolicy:LAPolicyDeviceOwnerAuthenticationWithBiometricsOrWatch error:nil])
            policy = LAPolicyDeviceOwnerAuthenticationWithBiometricsOrWatch;
    }
    if (![ctx canEvaluatePolicy:policy error:nil]) { result(NO); return; }
    [ctx evaluatePolicy:policy localizedReason:zh?@"验证身份以继续 OPS 敏感操作":@"Verify your identity for this sensitive OPS action" reply:^(BOOL ok,NSError *e){
        dispatch_async(dispatch_get_main_queue(), ^{ [ctx invalidate]; result(ok); });
    }];
}
static BOOL systemAction(NSDictionary *d, BOOL zh) {
    NSString *kind = d[@"kind"];
    if ([kind isEqual:@"haptic"]) {
        if (NSApp.active && !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion)
            [NSHapticFeedbackManager.defaultPerformer performFeedbackPattern:[d[@"align"] boolValue]?NSHapticFeedbackPatternAlignment:NSHapticFeedbackPatternGeneric performanceTime:NSHapticFeedbackPerformanceTimeNow];
    } else if ([kind isEqual:@"verify"]) {
        void (^finish)(BOOL) = ^(BOOL ok){
            emitOps([NSString stringWithFormat:@"reply:%@:%@",d[@"token"],ok?@"ok":@"cancel"]);
        };
        if ([NSUserDefaults.standardUserDefaults boolForKey:protectionKey]) verifyOwner(zh,finish);
        else finish(YES);
    } else if ([kind isEqual:@"notice"] || [kind isEqual:@"dismissNotice"]) {
        if (![NSBundle.mainBundle.bundlePath.pathExtension isEqual:@"app"]) return NO;
        if (!notifications) notifications = [OpsNotifications new];
        if ([kind isEqual:@"notice"]) [notifications send:d];
        else [notifications remove:d[@"id"]];
    } else return NO;
    return YES;
}
