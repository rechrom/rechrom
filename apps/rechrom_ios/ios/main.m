#import "RCViewController.h"

// Only the application entry point knows which Rust product to instantiate.
extern RCScene *rechrom_create(void *, const RCConfiguration *);

@interface RechromScene : UIResponder <UIWindowSceneDelegate>
@property(nonatomic, strong) UIWindow *window;
@property(nonatomic, strong) RCViewController *browser;
@end

@implementation RechromScene
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session
        options:(UISceneConnectionOptions *)options {
    NSURL *support = [NSFileManager.defaultManager URLsForDirectory:NSApplicationSupportDirectory
        inDomains:NSUserDomainMask].firstObject;
    NSURL *profile = [support URLByAppendingPathComponent:@"Rechrom" isDirectory:YES];
    self.browser = [[RCViewController alloc] initWithFactory:rechrom_create profile:profile];
    RCGestureWindow *window = [[RCGestureWindow alloc] initWithWindowScene:(UIWindowScene *)scene];
    [window enableGestureArbitration];
    self.window = window;
    self.window.rootViewController = self.browser;
    [self.window makeKeyAndVisible];
    [self scene:scene openURLContexts:options.URLContexts];
}
- (void)scene:(UIScene *)scene openURLContexts:(NSSet<UIOpenURLContext *> *)contexts {
    for (UIOpenURLContext *context in contexts) {
        NSString *scheme = context.URL.scheme.lowercaseString;
        if ([scheme isEqualToString:@"http"] || [scheme isEqualToString:@"https"])
            [self.browser openURL:context.URL];
    }
}
- (void)sceneDidBecomeActive:(UIScene *)scene { [self.browser setActive:YES]; }
- (void)sceneWillResignActive:(UIScene *)scene { [self.browser setActive:NO]; }
- (void)sceneDidEnterBackground:(UIScene *)scene { [self.browser setActive:NO]; }
- (void)sceneDidDisconnect:(UIScene *)scene {
    [self.browser disconnect];
    self.window = nil;
    self.browser = nil;
}
@end

@interface RechromApp : UIResponder <UIApplicationDelegate>
@end
@implementation RechromApp
@end

int main(int argc, char **argv) {
    @autoreleasepool {
        return UIApplicationMain(argc, argv, nil, NSStringFromClass(RechromApp.class));
    }
}
