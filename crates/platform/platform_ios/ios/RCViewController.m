#import "RCBridge.h"
#import <QuartzCore/QuartzCore.h>
#import <pthread.h>
#import <pthread/qos.h>

// A main-queue delivery retains this token, never a UIKit view or Rust scene.
@interface RCToken : NSObject
@property(nonatomic, weak) RCSurface *surface;
@end
@implementation RCToken
@end

RCTextInput *rc_text_client(const void *handle) {
    RCToken *token = (__bridge RCToken *)handle;
    RCSurface *surface = token.surface;
    return surface.scene ? surface : nil;
}

const void *rc_handle_create(void *view) {
    RCToken *token = [RCToken new];
    token.surface = (__bridge RCSurface *)view;
    return CFBridgingRetain(token);
}
void rc_handle_release(const void *token) { CFRelease(token); }
void rc_post(const void *handle, void *task) {
    RCToken *token = (__bridge RCToken *)handle;
    dispatch_async(dispatch_get_main_queue(), ^{
        rc_run_task(token.surface.scene, task);
    });
}
void rc_set_presentation_priority(void) {
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
}
void rc_close(void *view) {
    __weak RCSurface *surface = (__bridge RCSurface *)view;
    dispatch_async(dispatch_get_main_queue(), ^{
        UISceneSession *session = surface.window.windowScene.session;
        if (session) {
            [UIApplication.sharedApplication requestSceneSessionDestruction:session options:nil
                errorHandler:^(NSError *error) { NSLog(@"Closing Rechrom failed: %@", error); }];
        }
    });
}
void rc_title(void *view, const uint8_t *bytes, size_t length) {
    RCSurface *surface = (__bridge RCSurface *)view;
    NSString *title = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
    surface.window.windowScene.title = title;
    surface.content.accessibilityLabel = title;
}
void rc_arm_link(void *view) {
    RCSurface *surface = (__bridge RCSurface *)view;
    surface.linkEnabled = YES;
    if (surface.active) surface.link.paused = NO;
}

static void releasePixels(void *owner, const void *data, size_t size) {
    rc_release_frame(owner);
}

// The CGDataProvider holds the original renderer allocation until Core
// Animation releases the last image reference. Never reuse an in-flight buffer.
bool rc_present(void *view, void *owner, const uint32_t *pixels, uint32_t width, uint32_t height) {
    RCSurface *surface = (__bridge RCSurface *)view;
    RCGeometry current = surface.geometry;
    if (width != current.width || height != current.height || !surface.scene) {
        rc_release_frame(owner);
        return false;
    }
    size_t stride = (size_t)width * sizeof(uint32_t);
    CGDataProviderRef provider = CGDataProviderCreateWithData(owner, pixels, stride * height, releasePixels);
    if (!provider) {
        rc_release_frame(owner);
        return false;
    }
    CGColorSpaceRef color = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGImageRef image = CGImageCreate(width, height, 8, 32, stride, color,
        kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst, provider,
        NULL, false, kCGRenderingIntentDefault);
    CGColorSpaceRelease(color);
    CGDataProviderRelease(provider);
    if (!image) return false;
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    surface.layer.contents = (__bridge id)image;
    [CATransaction commit];
    CGImageRelease(image);
    return true;
}

@implementation RCSurface

- (RCGeometry)geometry {
    UIWindowScene *scene = self.window.windowScene;
    UIScreen *screen = scene.screen;
    CGRect rect = [self convertRect:self.bounds toCoordinateSpace:screen.coordinateSpace];
    CGSize size = screen.coordinateSpace.bounds.size;
    CGFloat scale = screen.scale;
    uint16_t angle = 0;
    switch (scene.interfaceOrientation) {
        case UIInterfaceOrientationLandscapeLeft: angle = 90; break;
        case UIInterfaceOrientationLandscapeRight: angle = 270; break;
        case UIInterfaceOrientationPortraitUpsideDown: angle = 180; break;
        default: break;
    }
    return (RCGeometry){
        .width = lround(self.bounds.size.width * scale), .height = lround(self.bounds.size.height * scale),
        .scale = scale, .x = lround(rect.origin.x), .y = lround(rect.origin.y),
        .screenWidth = lround(size.width), .screenHeight = lround(size.height),
        .hz = (uint32_t)screen.maximumFramesPerSecond, .angle = angle,
        .p3 = self.traitCollection.displayGamut == UIDisplayGamutP3,
    };
}

- (void)tick:(CADisplayLink *)link {
    // external_begin_frame_source_ios.mm:109-120,155-185. Keep the link
    // running between consecutive frames. Pause on the first idle pulse.
    if (!self.active || !self.scene) {
        link.paused = YES;
        return;
    }
    CFTimeInterval now = CACurrentMediaTime();
    CFTimeInterval timestamp = MIN(now, link.timestamp);
    CFTimeInterval interval = link.targetTimestamp - timestamp;
    if (timestamp <= 0 || interval <= 0) return;
    self.linkEnabled = rc_tick(self.scene, now - timestamp, interval);
    if (!self.linkEnabled) link.paused = YES;
}

// Source: content/browser/renderer_host/render_widget_host_view_ios_uiview.mm:239-287.
// UITouch has a stable identity for a contact. UIKit coordinates are already
// points in the surface, including when the keyboard resizes the surface.
- (void)contacts:(NSSet<UITouch *> *)touches phase:(uint8_t)phase event:(UIEvent *)event {
    if (!self.scene) return;
    for (UITouch *touch in touches) {
        // UIKit includes the latest point in the coalesced array. Its
        // historical UITouch objects do not identify distinct fingers.
        NSArray<UITouch *> *batch = phase == 1 ? [event coalescedTouchesForTouch:touch] : nil;
        NSUInteger count = MAX(batch.count, 1u);
        RCSample single;
        __attribute__((objc_precise_lifetime)) NSMutableData *storage = count > 1 ? [NSMutableData dataWithLength:count * sizeof(RCSample)] : nil;
        RCSample *samples = storage ? storage.mutableBytes : &single;
        for (NSUInteger j = 0; j < count; ++j) {
            UITouch *point = batch.count ? batch[j] : touch;
            CGPoint p = [point preciseLocationInView:self];
            samples[j] = (RCSample){
                .identity = (uintptr_t)(__bridge void *)touch,
                .x = p.x, .y = p.y, .age = point.timestamp,
                .pressure = point.maximumPossibleForce > 0 ? point.force / point.maximumPossibleForce : NAN,
                .radius = point.majorRadius, .phase = phase, .pencil = touch.type == UITouchTypePencil,
            };
        }
        CFTimeInterval now = CACurrentMediaTime();
        for (NSUInteger j = 0; j < count; ++j) samples[j].age = now - samples[j].age;
        rc_touch(self.scene, samples, count);
    }
}
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event {
    // RenderWidgetUIView::touchesBegan also restores a displaced responder
    // when tapping an already-focused field produces no new text state.
    if (self.scene && self.active && !self.isFirstResponder) [self becomeFirstResponder];
    [self contacts:touches phase:0 event:event];
}
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event { [self contacts:touches phase:1 event:event]; }
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event { [self contacts:touches phase:2 event:event]; }
- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event {
    if (self.scene) rc_cancel_touches(self.scene);
}
- (void)editMenu:(UILongPressGestureRecognizer *)recognizer {
    if (recognizer.state == UIGestureRecognizerStateBegan) {
        [self showMenuAt:[recognizer locationInView:self]];
    }
}
@end

@implementation RCViewController {
    RCFactory _factory;
    NSURL *_profile;
    RCSurface *_surface;
    RCGeometry _last;
    NSURL *_pendingURL;
    BOOL _disconnected;
}

- (instancetype)initWithFactory:(RCFactory)factory profile:(NSURL *)directory {
    if ((self = [super initWithNibName:nil bundle:nil])) {
        _factory = factory;
        _profile = directory;
    }
    return self;
}

- (void)loadView {
    self.view = [UIView new];
    self.view.backgroundColor = UIColor.systemBackgroundColor;
    _surface = [[RCSurface alloc] initWithFrame:CGRectZero];
    _surface.content = [[UIAccessibilityElement alloc] initWithAccessibilityContainer:_surface];
    _surface.content.accessibilityIdentifier = @"Rechrom.Surface";
    _surface.content.accessibilityLabel = @"Rechrom";
    _surface.opaque = YES;
    // While the keyboard changes the viewport, keep the last CGImage at
    // its original scale until the renderer supplies the resized frame.
    _surface.contentMode = UIViewContentModeTopLeft;
    _surface.clipsToBounds = YES;
    _surface.multipleTouchEnabled = YES;
    _surface.translatesAutoresizingMaskIntoConstraints = NO;
    _surface.accessibilityElements = @[_surface.content];
    UILongPressGestureRecognizer *menu = [[UILongPressGestureRecognizer alloc]
        initWithTarget:_surface action:@selector(editMenu:)];
    menu.cancelsTouchesInView = NO;
    menu.delaysTouchesEnded = NO;
    [_surface addGestureRecognizer:menu];
    [self.view addSubview:_surface];
    UILayoutGuide *safe = self.view.safeAreaLayoutGuide;
    // The docked keyboard guide tracks interactive dismissal. Floating iPad
    // keyboards do not shrink the entire viewport.
    [NSLayoutConstraint activateConstraints:@[
        [_surface.topAnchor constraintEqualToAnchor:safe.topAnchor],
        [_surface.leadingAnchor constraintEqualToAnchor:safe.leadingAnchor],
        [_surface.trailingAnchor constraintEqualToAnchor:safe.trailingAnchor],
        [_surface.bottomAnchor constraintEqualToAnchor:self.view.keyboardLayoutGuide.topAnchor],
    ]];
}

- (void)viewDidLayoutSubviews {
    [super viewDidLayoutSubviews];
    [self updateGeometry:NO];
}

// external_begin_frame_source_ios.mm:129-150. Never use the preferred
// refresh rate as the elapsed time of a variable refresh display.
- (void)updateRefreshRate:(uint32_t)hz {
    if (@available(iOS 15.0, *)) {
        float maximum = MAX(hz, 1u);
        _surface.link.preferredFrameRateRange = CAFrameRateRangeMake(1.f, maximum, maximum);
    }
}

- (void)updateGeometry:(BOOL)resume {
    if (_disconnected || !_surface.window.windowScene || CGRectIsEmpty(_surface.bounds)) return;
    RCGeometry g = _surface.geometry;
    if (!g.width || !g.height) return;
    _surface.content.accessibilityFrameInContainerSpace = _surface.bounds;
    if (_surface.contentScaleFactor != g.scale) _surface.contentScaleFactor = g.scale;
    if (!_surface.scene) {
        _last = g;
        _surface.link = [CADisplayLink displayLinkWithTarget:_surface selector:@selector(tick:)];
        _surface.link.paused = YES;
        [self updateRefreshRate:g.hz];
        [_surface.link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
        NSString *language = NSLocale.preferredLanguages.firstObject ?: NSLocale.currentLocale.localeIdentifier;
        RCConfiguration config = {
            .profile = _profile.fileSystemRepresentation,
            .locale = language.UTF8String, .zone = NSTimeZone.localTimeZone.name.UTF8String,
            .systemVersion = UIDevice.currentDevice.systemVersion.UTF8String,
            .tablet = self.traitCollection.userInterfaceIdiom == UIUserInterfaceIdiomPad, .geometry = g,
        };
        _surface.scene = _factory((__bridge void *)_surface, &config);
        if (!_surface.scene) {
            [self disconnect];
            NSLog(@"Rechrom failed to attach the iOS window");
            return;
        }
        if (!_surface.active) rc_suspend(_surface.scene);
        else [_surface becomeFirstResponder];
        if (_pendingURL) [self openURL:_pendingURL];
        return;
    }
    if (g.hz != _last.hz) [self updateRefreshRate:g.hz];
    if (resume || g.width != _last.width || g.height != _last.height || g.scale != _last.scale ||
        g.x != _last.x || g.y != _last.y || g.hz != _last.hz || g.p3 != _last.p3 ||
        g.angle != _last.angle || g.screenWidth != _last.screenWidth || g.screenHeight != _last.screenHeight) {
        _last = g;
        rc_geometry(_surface.scene, &g, resume);
    }
}

- (void)setActive:(BOOL)active {
    [self loadViewIfNeeded];
    if (_surface.active == active || _disconnected) return;
    _surface.active = active;
    if (active) {
        [self.view layoutIfNeeded];
        [self updateGeometry:YES];
        if (_surface.scene && !_surface.isFirstResponder) [_surface becomeFirstResponder];
        if (_surface.scene) rc_focus(_surface.scene, true);
        _surface.link.paused = !_surface.linkEnabled;
    } else {
        _surface.link.paused = YES;
        [_surface resignFirstResponder];
        if (_surface.scene) {
            rc_focus(_surface.scene, false);
            rc_suspend(_surface.scene);
        }
    }
}
- (void)openURL:(NSURL *)url {
    if (!_surface.scene) { _pendingURL = url; return; }
    _pendingURL = nil;
    rc_open(_surface.scene, url.absoluteString.UTF8String);
}
- (void)disconnect {
    _disconnected = YES;
    [_surface.link invalidate];
    _surface.link = nil;
    RCScene *scene = _surface.scene;
    _surface.scene = NULL;
    [_surface resignFirstResponder];
    if (scene) rc_disconnect(scene);
}
- (void)dealloc { [self disconnect]; }
@end
