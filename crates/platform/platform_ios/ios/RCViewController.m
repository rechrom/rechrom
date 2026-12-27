#import "RCBridge.h"
#import "RCIOSurface.h"
#import <UIKit/UIUpdateActionPhase.h>
#import <UIKit/UIUpdateInfo.h>
#import <UIKit/UIUpdateLink.h>
#import <QuartzCore/QuartzCore.h>
#import <pthread.h>
#import <pthread/qos.h>

#if defined(RC_SCROLL_PROBE)
extern void rc_probe_wait(RCFrameWait wait, double model, double limit, double entry);
extern void rc_probe_tick(double model, double period, bool input, bool animationTick, double start, double end);
extern CGFloat rc_probe_hit_x(CGFloat x);
extern void rc_probe_touch(RCSurface *surface, UITouch *touch, const RCTouchDelivery *delivery, uint8_t phase, double sampleTime);
#endif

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

@interface RCSurface ()
@property(nonatomic, strong) RCIOSurface *output;
@property(nonatomic, strong) UIUpdateLink *updates API_AVAILABLE(ios(18.0));
@property(nonatomic, strong) CADisplayLink *displayLink;
- (void)setFrameDemand:(BOOL)needed;
@end

void rc_arm_link(void *view) {
    [(__bridge RCSurface *)view setFrameDemand:YES];
}

// Resolve the view exactly once, at attachment on the main queue.
const void *rc_output_retain(void *view) {
    return CFBridgingRetain(((__bridge RCSurface *)view).output);
}

@implementation RCSurface {
    CFTimeInterval _lastModel, _lastPresentation, _waitUntil;
    BOOL _needsFrames, _inputPending, _animationTick;
}

// Each IOSurface contains a complete frame. Suppress only the transition
// between frames, including when the host is animating this view.
- (id<CAAction>)actionForLayer:(CALayer *)layer forKey:(NSString *)key {
    if ([key isEqualToString:@"contents"] && layer == self.layer) return NSNull.null;
    return [super actionForLayer:layer forKey:key];
}

// Keep scheduling estimates within the requested active range. Idle
// windows do not request continuous updates.
static const float RCMinimumActiveFPS = 30.f;

// UIUpdateLink owns BeginFrame. A UI update can dispatch touches and
// commit without ticking display animations. Observe that phase separately
// so an input-only update cannot consume time on the deceleration clock.
- (void)installFrameSource {
    self.displayLink = [CADisplayLink displayLinkWithTarget:self selector:@selector(tick:)];
    self.displayLink.paused = YES;
    [self.displayLink addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    if (@available(iOS 18.0, *)) {
        __weak RCSurface *weakSurface = self;
        self.updates = [UIUpdateLink updateLinkForView:self];
        [self.updates addActionToPhase:UIUpdateActionPhase.afterCADisplayLinkDispatch
                              handler:^(UIUpdateLink *link, UIUpdateInfo *info) {
            [weakSurface updateLinkDidFire:info];
        }];
        [self.updates addActionToPhase:UIUpdateActionPhase.beforeCATransactionCommit
                              handler:^(UIUpdateLink *link, UIUpdateInfo *info) {
            [weakSurface beforeCommit:info];
        }];
    }
}

- (void)updateRefreshRate:(uint32_t)hz {
    _lastPresentation = 0;
    float maximum = MAX(hz, 1u);
    if (@available(iOS 18.0, *)) {
        self.updates.preferredFrameRateRange = CAFrameRateRangeMake(MIN(RCMinimumActiveFPS, maximum), maximum, maximum);
    }
    self.displayLink.preferredFrameRateRange = CAFrameRateRangeMake(1.f, maximum, maximum);
}

- (void)setFrameDemand:(BOOL)needed {
    _needsFrames = needed;
    BOOL running = self.active && needed;
    if (!running) _lastPresentation = 0;
    if (@available(iOS 18.0, *)) {
        // Stay enabled as an idle observer so the first touch can use
        // this very update. Only force new updates while work is pending.
        if (self.updates.requiresContinuousUpdates != running)
            self.updates.requiresContinuousUpdates = running;
    }
    self.displayLink.paused = !running;
    if (!running) _animationTick = NO;
}

- (void)updateTouchSequence:(uint32_t)startID {
    UIWindow *window = self.window;
    if ([window isKindOfClass:RCGestureWindow.class])
        [(RCGestureWindow *)window updateTouchSequence:startID surface:self];
}

- (void)observeWhileActive:(BOOL)active {
    if (@available(iOS 18.0, *)) self.updates.enabled = active;
    [self setFrameDemand:_needsFrames];
    if (!active) {
        [self updateTouchSequence:0];
        _waitUntil = 0;
        _lastModel = 0;
        _inputPending = NO;
    }
}

- (void)detachFrameSource {
    self.active = NO;
    [self observeWhileActive:NO];
    if (@available(iOS 18.0, *)) self.updates = nil;
    [self.displayLink invalidate];
    self.displayLink = nil;
}

- (RCGeometry)geometryInView:(UIView *)container {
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
    // The keyboard clips the surface's superview, so its propagated safe
    // insets can disappear. Measure the controller's safe area in the
    // full surface instead. Keyboard overlap is reported separately.
    CGRect safe = [self convertRect:container.safeAreaLayoutGuide.layoutFrame fromView:container];
    return (RCGeometry){
        .width = lround(self.bounds.size.width * scale), .height = lround(self.bounds.size.height * scale),
        .scale = scale, .x = lround(rect.origin.x), .y = lround(rect.origin.y),
        .screenWidth = lround(size.width), .screenHeight = lround(size.height),
        .hz = (uint32_t)screen.maximumFramesPerSecond, .angle = angle,
        .safeTop = lround(MAX(0, CGRectGetMinY(safe) - CGRectGetMinY(self.bounds))),
        .safeBottom = lround(MAX(0, CGRectGetMaxY(self.bounds) - CGRectGetMaxY(safe))),
        .p3 = self.traitCollection.displayGamut == UIDisplayGamutP3,
    };
}

- (void)pulse:(CFTimeInterval)model period:(CFTimeInterval)period target:(CFTimeInterval)target
    animationTick:(BOOL)animationTick {
    if (!self.active || !self.scene || !_needsFrames || !(model > _lastModel)) return;
    // Preserve the source clock even if UIKit delivered this callback early.
    // The interval is a scheduling hint, never the elapsed physics time.
    if (!(period > 0)) period = 1.0 / MAX(1, self.window.windowScene.screen.maximumFramesPerSecond);
    BOOL input = _inputPending;
    _inputPending = NO;
    _lastModel = model;
    _lastPresentation = target;
    double start = CACurrentMediaTime();
    RC_FRAME_EVENT(self.output, "FramePulse",
                   "start=%{public}.9f model=%{public}.9f estimated=%{public}.9f input=%{public}d",
                   start, model, target, input);
    // Every UIUpdateLink frame can produce an image, including the frame
    // that carries the last move and lift together.
    BOOL hasPreCommit = NO;
    if (@available(iOS 18.0, *)) hasPreCommit = YES;
    BOOL next = rc_tick(self.scene, model, start, period, target, input, hasPreCommit, animationTick);
    // Reserve the tail for UIKit even after a missed refresh or idle period.
    _waitUntil = next && hasPreCommit ? start + 0.75 * MIN(period, 1.0 / 60.0) : 0;
#if defined(RC_SCROLL_PROBE)
    rc_probe_tick(model, period, input, animationTick, start, CACurrentMediaTime());
#endif
    if (next != _needsFrames) [self setFrameDemand:next];
}

- (void)updateLinkDidFire:(UIUpdateInfo *)info API_AVAILABLE(ios(18.0)) {
    if (!_needsFrames) return;
    // UIUpdateInfo has no nominal interval. Measure consecutive presentation
    // targets. The completion deadline describes the app's work budget.
    CFTimeInterval target = info.estimatedPresentationTime;
    CFTimeInterval period = _lastPresentation > 0 ? target - _lastPresentation : 0;
    // A missed update must not extend the next input deadline without bound.
    period = MIN(period, 1.0 / RCMinimumActiveFPS);
    BOOL animationTick = _animationTick;
    _animationTick = NO;
    [self pulse:info.modelTime period:period target:target animationTick:animationTick];
}

- (void)beforeCommit:(UIUpdateInfo *)info API_AVAILABLE(ios(18.0)) {
    if (!_waitUntil || !self.active || !self.scene || info.modelTime != _lastModel) return;
    CFTimeInterval limit = MIN(_waitUntil, info.completionDeadlineTime - 0.001);
    _waitUntil = 0;
    CFTimeInterval start = CACurrentMediaTime();
    // The worker can finish without executing any main-queue task.
    // If time runs out, take whatever is ready and leave late delivery queued.
    RCFrameWait wait = rc_wait_frame(self.scene, _lastModel, limit, start);
    [self.output deliverPending];
#if defined(RC_SCROLL_PROBE)
    rc_probe_wait(wait, _lastModel, limit, start);
#endif
    RC_FRAME_EVENT(self.output, "FrameWait",
                   "model=%{public}.9f duration=%{public}.9f calls=%{public}u timeout=%{public}d expired=%{public}d",
                   _lastModel, wait.end - wait.start, wait.calls, wait.timedOut, wait.expired);
}

- (void)tick:(CADisplayLink *)link {
#if defined(RC_SCROLL_PROBE)
    if (self.observeFrame) self.observeFrame(link);
#endif
    if (@available(iOS 18.0, *)) {
        _animationTick = YES;
        return;
    }
    // external_begin_frame_source_ios.mm:109-120,155-185. iOS 16 and 17.
    [self pulse:link.timestamp period:link.targetTimestamp - link.timestamp
          target:link.targetTimestamp animationTick:YES];
}

// Source: content/browser/renderer_host/render_widget_host_view_ios_uiview.mm:239-287.
// UITouch has a stable identity for a contact. UIKit coordinates are points
// in the surface, including when the keyboard resizes the surface.
- (void)dispatchTouch:(UITouch *)touch phase:(uint8_t)phase event:(UIEvent *)event {
    if (!self.scene || !self.active) return;
    if (phase == 3) {
        [self cancelContacts];
        return;
    }
    // Restore a displaced responder even when the text state is unchanged.
    if (phase == 0 && !self.isFirstResponder) [self becomeFirstResponder];
    RCTouchDelivery delivery = {
        .time = CACurrentMediaTime(),
        .maximumFPS = self.window.windowScene.screen.maximumFramesPerSecond,
    };
    _inputPending = YES;
    // UIKit includes the latest point. Historical UITouch objects do
    // not identify distinct contacts or separate recognizer actions.
    NSArray<UITouch *> *batch = phase == 1 ? [event coalescedTouchesForTouch:touch] : nil;
    NSUInteger count = MAX(batch.count, 1u);
    RCSample single;
    __attribute__((objc_precise_lifetime)) NSMutableData *storage =
        count > 1 ? [NSMutableData dataWithLength:count * sizeof(RCSample)] : nil;
    RCSample *samples = storage ? storage.mutableBytes : &single;
    for (NSUInteger j = 0; j < count; ++j) {
        UITouch *point = batch.count ? batch[j] : touch;
        CGPoint p = [point preciseLocationInView:self];
#if defined(RC_SCROLL_PROBE)
        p.x = rc_probe_hit_x(p.x);
#endif
        samples[j] = (RCSample){
            .identity = (uintptr_t)(__bridge void *)touch,
            .x = p.x, .y = p.y, .timestamp = point.timestamp,
            .pressure = point.maximumPossibleForce > 0 ? point.force / point.maximumPossibleForce : NAN,
            .radius = point.majorRadius, .phase = phase, .pencil = touch.type == UITouchTypePencil,
        };
    }
    const RCTouchDelivery *timing = touch.type == UITouchTypeDirect ? &delivery : NULL;
    RC_FRAME_EVENT(self.output, "TouchBatch",
                   "phase=%{public}u count=%{public}lu first=%{public}.9f last=%{public}.9f delivery=%{public}.9f",
                   (unsigned)phase, (unsigned long)count, samples[0].timestamp, samples[count-1].timestamp, delivery.time);
#if defined(RC_SCROLL_PROBE)
    rc_probe_touch(self, touch, timing, phase, samples[count-1].timestamp);
#endif
    uint32_t startID = rc_touch(self.scene, samples, count, timing, CACurrentMediaTime());
    if (phase != 1) [self updateTouchSequence:startID];
    if (!_needsFrames) [self setFrameDemand:YES];
}

- (void)cancelContacts {
    [self updateTouchSequence:0];
    if (self.scene) rc_cancel_touches(self.scene);
}

// Plain UIWindow embedders receive raw input here. RCGestureWindow has
// already forwarded it before UIKit dispatch, including delayed callbacks.
- (void)contacts:(NSSet<UITouch *> *)touches phase:(uint8_t)phase event:(UIEvent *)event {
    if ([self.window isKindOfClass:RCGestureWindow.class]) return;
    if (phase == 2) {
        for (UITouch *other in [event touchesForView:self]) {
            if (other.phase == UITouchPhaseBegan) [self dispatchTouch:other phase:0 event:event];
        }
    }
    for (UITouch *touch in touches) [self dispatchTouch:touch phase:phase event:event];
}
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event { [self contacts:touches phase:0 event:event]; }
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event { [self contacts:touches phase:1 event:event]; }
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event { [self contacts:touches phase:2 event:event]; }
- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event {
    // A recognizer can cancel the view without a cancelled window event.
    [self cancelContacts];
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
    uint32_t _viewportInsetBottom;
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
    _surface.opaque = NO;
    // Never resample a previous frame during a window resize.
    _surface.contentMode = UIViewContentModeTopLeft;
    _surface.output = [[RCIOSurface alloc] initWithLayer:_surface.layer];
    if (!_surface.output) {
        NSLog(@"Rechrom failed to create an output surface");
        [self disconnect];
        return;
    }
    _surface.clipsToBounds = YES;
    _surface.multipleTouchEnabled = YES;
    _surface.translatesAutoresizingMaskIntoConstraints = NO;
    _surface.accessibilityElements = @[_surface.content];
    UILongPressGestureRecognizer *menu = [[UILongPressGestureRecognizer alloc]
        initWithTarget:_surface action:@selector(editMenu:)];
    menu.cancelsTouchesInView = NO;
    menu.delaysTouchesEnded = NO;
    [_surface addGestureRecognizer:menu];
    UIView *viewport = [UIView new];
    viewport.translatesAutoresizingMaskIntoConstraints = NO;
    viewport.clipsToBounds = YES;
    [self.view addSubview:viewport];
    [viewport addSubview:_surface];
    [_surface installFrameSource];
    UILayoutGuide *safe = self.view.safeAreaLayoutGuide;
    // A docked keyboard occludes the widget without resizing its backing
    // store. Draw behind the status bar and home indicator. The probe's
    // comparison scroll view still occupies the original safe rectangle.
    NSLayoutYAxisAnchor *top = safe.topAnchor;
    NSLayoutYAxisAnchor *bottom = safe.bottomAnchor;
    NSLayoutYAxisAnchor *clip = self.view.keyboardLayoutGuide.topAnchor;
#if !defined(RC_SCROLL_PROBE)
    top = self.view.topAnchor;
    bottom = self.view.bottomAnchor;
    if (@available(iOS 17.0, *)) {
        self.view.keyboardLayoutGuide.usesBottomSafeArea = NO;
    } else {
        clip = bottom;
    }
#endif
    [NSLayoutConstraint activateConstraints:@[
        [viewport.topAnchor constraintEqualToAnchor:top],
        [viewport.leadingAnchor constraintEqualToAnchor:safe.leadingAnchor],
        [viewport.trailingAnchor constraintEqualToAnchor:safe.trailingAnchor],
        [viewport.bottomAnchor constraintEqualToAnchor:clip],
        [_surface.topAnchor constraintEqualToAnchor:viewport.topAnchor],
        [_surface.leadingAnchor constraintEqualToAnchor:viewport.leadingAnchor],
        [_surface.trailingAnchor constraintEqualToAnchor:viewport.trailingAnchor],
        [_surface.bottomAnchor constraintEqualToAnchor:bottom],
    ]];
}

- (void)viewDidLayoutSubviews {
    [super viewDidLayoutSubviews];
    // The clipping viewport is our direct child. Finish its own layout
    // before reading the nested surface bounds and keyboard overlap.
    [_surface.superview layoutIfNeeded];
    [self updateGeometry:NO];
    if (!_surface.scene) return;
    // Only a docked keyboard removes space from the visual viewport.
    CGFloat keyboardTop = CGRectGetMinY(self.view.keyboardLayoutGuide.layoutFrame);
    CGFloat surfaceBottom = CGRectGetMaxY([_surface convertRect:_surface.bounds toView:self.view]);
    CGFloat overlap = keyboardTop < CGRectGetMaxY(self.view.safeAreaLayoutGuide.layoutFrame)
        ? surfaceBottom - keyboardTop : 0;
    uint32_t bottom = lround(MAX(0, overlap) * _last.scale);
    if (bottom != _viewportInsetBottom) {
        _viewportInsetBottom = bottom;
        rc_viewport_inset_bottom(_surface.scene, bottom);
    }
}

- (void)updateGeometry:(BOOL)resume {
    if (_disconnected || !_surface.window.windowScene || CGRectIsEmpty(_surface.bounds)) return;
    RCGeometry g = [_surface geometryInView:self.view];
    if (!g.width || !g.height) return;
    _surface.content.accessibilityFrameInContainerSpace = _surface.bounds;
    if (_surface.contentScaleFactor != g.scale) _surface.contentScaleFactor = g.scale;
    [_surface.output resize:g];
    if (!_surface.scene) {
        _last = g;
        [_surface updateRefreshRate:g.hz];
        NSString *language = NSLocale.preferredLanguages.firstObject ?: NSLocale.currentLocale.localeIdentifier;
        RCConfiguration config = {
            .profile = _profile.fileSystemRepresentation,
            .locale = language.UTF8String, .zone = NSTimeZone.localTimeZone.name.UTF8String,
            .systemVersion = UIDevice.currentDevice.systemVersion.UTF8String,
            .reduceMotion = UIAccessibilityIsReduceMotionEnabled(),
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
    if (g.hz != _last.hz) [_surface updateRefreshRate:g.hz];
    if (resume || g.width != _last.width || g.height != _last.height || g.scale != _last.scale ||
        g.x != _last.x || g.y != _last.y || g.hz != _last.hz || g.p3 != _last.p3 ||
        g.safeTop != _last.safeTop || g.safeBottom != _last.safeBottom ||
        g.angle != _last.angle || g.screenWidth != _last.screenWidth || g.screenHeight != _last.screenHeight) {
        _last = g;
        rc_geometry(_surface.scene, &g, resume);
    }
}

- (void)setActive:(BOOL)active {
    [self loadViewIfNeeded];
    if (_surface.active == active || _disconnected) return;
    _surface.active = active;
    [_surface observeWhileActive:active];
    [_surface.output setActive:active];
    if (active) {
        [self.view layoutIfNeeded];
        [self updateGeometry:YES];
        if (_surface.scene && !_surface.isFirstResponder) [_surface becomeFirstResponder];
        if (_surface.scene) rc_focus(_surface.scene, true);
    } else {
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
    if (_disconnected) return;
    _disconnected = YES;
    [_surface detachFrameSource];
    [_surface.output disconnect];
    _surface.output = nil;
    RCScene *scene = _surface.scene;
    _surface.scene = NULL;
    [_surface resignFirstResponder];
    if (scene) rc_disconnect(scene);
}
- (void)dealloc { [self disconnect]; }
@end
