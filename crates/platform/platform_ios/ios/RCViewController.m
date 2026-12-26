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
extern void rc_probe_tick(double model, double period, bool input, double start, double end);
extern bool rc_probe_tracks(RCSurface *surface, UITouch *touch);
extern CGFloat rc_probe_hit_x(CGFloat x);
extern void rc_probe_pan(RCSurface *surface, UITouch *touch, const RCPan *pan, uint8_t phase, double sampleTime);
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

@interface RCSurface () <UIGestureRecognizerDelegate>
@property(nonatomic, strong) RCIOSurface *output;
@property(nonatomic, strong) UIPanGestureRecognizer *pan;
@property(nonatomic, strong) UIUpdateLink *updates API_AVAILABLE(ios(18.0));
@property(nonatomic, strong) CADisplayLink *legacyLink;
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
    BOOL _needsFrames, _inputPending;
    BOOL _recognized, _rebased, _released;
    CGPoint _translation, _releaseVelocity;
}

// Each IOSurface contains a complete frame. Suppress only the transition
// between frames, including when the host is animating this view.
- (id<CAAction>)actionForLayer:(CALayer *)layer forKey:(NSString *)key {
    if ([key isEqualToString:@"contents"] && layer == self.layer) return NSNull.null;
    return [super actionForLayer:layer forKey:key];
}

- (void)observeInput {
    self.pan = [[UIPanGestureRecognizer alloc] initWithTarget:self action:@selector(observePan:)];
    // Only direct contacts share the scroll-view pan. Indirect input
    // and Pencil retain their own raw event streams.
    self.pan.allowedTouchTypes = @[@(UITouchTypeDirect)];
    self.pan.cancelsTouchesInView = NO;
    self.pan.delaysTouchesBegan = NO;
    self.pan.delaysTouchesEnded = NO;
    self.pan.delegate = self;
    [self addGestureRecognizer:self.pan];
}

#if defined(RC_SCROLL_PROBE)
// The diagnostic host attaches this observer to a common ancestor.
- (BOOL)gestureRecognizer:(UIGestureRecognizer *)gesture shouldReceiveTouch:(UITouch *)touch {
    return gesture != self.pan || rc_probe_tracks(self, touch);
}
#endif

- (BOOL)gestureRecognizer:(UIGestureRecognizer *)gesture
    shouldRecognizeSimultaneouslyWithGestureRecognizer:(UIGestureRecognizer *)other {
    return gesture == self.pan;
}

- (void)resetObservation {
    _recognized = _rebased = _released = NO;
    _translation = _releaseVelocity = CGPointZero;
}

- (void)observePan:(UIPanGestureRecognizer *)pan {
    CGPoint position = [pan translationInView:self.window];
    switch (pan.state) {
        case UIGestureRecognizerStateBegan:
            _rebased = CGPointEqualToPoint(position, CGPointZero) &&
                       !CGPointEqualToPoint(_translation, CGPointZero);
            _released = NO;
            break;
        case UIGestureRecognizerStateChanged:
            break;
        case UIGestureRecognizerStateEnded:
            _releaseVelocity = [pan velocityInView:self.window];
            _released = YES;
            break;
        default:
            [self resetObservation];
            return;
    }
    _translation = position;
    _recognized = YES;
}

// Keep scheduling estimates within the requested active range. Idle
// windows do not request continuous updates.
static const float RCMinimumActiveFPS = 30.f;

// The Rust VSyncProvider owns demand. Select one native source for the
// lifetime of this surface. Both run on the UI thread.
- (void)installFrameSource {
    if (@available(iOS 18.0, *)) {
        __weak RCSurface *weakSurface = self;
        self.updates = [UIUpdateLink updateLinkForView:self];
        [self.updates addActionToPhase:UIUpdateActionPhase.beforeCADisplayLinkDispatch
                              handler:^(UIUpdateLink *link, UIUpdateInfo *info) {
            [weakSurface updateLinkDidFire:info];
        }];
        [self.updates addActionToPhase:UIUpdateActionPhase.beforeCATransactionCommit
                              handler:^(UIUpdateLink *link, UIUpdateInfo *info) {
            [weakSurface beforeCommit:info];
        }];
    } else {
        self.legacyLink = [CADisplayLink displayLinkWithTarget:self selector:@selector(tick:)];
        self.legacyLink.paused = YES;
        [self.legacyLink addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    }
}

- (void)updateRefreshRate:(uint32_t)hz {
    _lastPresentation = 0;
    float maximum = MAX(hz, 1u);
    if (@available(iOS 18.0, *)) {
        self.updates.preferredFrameRateRange = CAFrameRateRangeMake(MIN(RCMinimumActiveFPS, maximum), maximum, maximum);
    } else {
        self.legacyLink.preferredFrameRateRange = CAFrameRateRangeMake(1.f, maximum, maximum);
    }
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
    } else {
        self.legacyLink.paused = !running;
    }
}

- (void)observeWhileActive:(BOOL)active {
    if (@available(iOS 18.0, *)) self.updates.enabled = active;
    [self setFrameDemand:_needsFrames];
    if (!active) {
        _waitUntil = 0;
        _lastModel = 0;
        _inputPending = NO;
        [self resetObservation];
    }
}

- (void)detachFrameSource {
    self.active = NO;
    [self observeWhileActive:NO];
    if (@available(iOS 18.0, *)) {
        self.updates = nil;
    } else {
        [self.legacyLink invalidate];
        self.legacyLink = nil;
    }
}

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

- (void)pulse:(CFTimeInterval)model period:(CFTimeInterval)period target:(CFTimeInterval)target {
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
    // Reserve the tail of this update for UIKit. Never extend a wait to
    // cover a missed refresh or a long period after idle.
    BOOL waitForOutput = !self.legacyLink && (!input || _recognized);
    BOOL next = rc_tick(self.scene, model, start, period, target, input, waitForOutput);
    _waitUntil = next && waitForOutput ? start + 0.75 * MIN(period, 1.0 / 60.0) : 0;
#if defined(RC_SCROLL_PROBE)
    rc_probe_tick(model, period, input, start, CACurrentMediaTime());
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
    [self pulse:info.modelTime period:period target:target];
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
    // external_begin_frame_source_ios.mm:109-120,155-185. iOS 16 and 17.
    [self pulse:link.timestamp period:link.targetTimestamp - link.timestamp target:link.targetTimestamp];
}

// Source: content/browser/renderer_host/render_widget_host_view_ios_uiview.mm:239-287.
// UITouch has a stable identity for a contact. UIKit coordinates are points
// in the surface, including when the keyboard resizes the surface.
- (void)contacts:(NSSet<UITouch *> *)touches phase:(uint8_t)phase event:(UIEvent *)event {
    if (!self.scene || !self.active || !touches.count) return;
    CFTimeInterval delivery = CACurrentMediaTime();
    _inputPending = YES;
    // touchesEnded: can precede touchesBegan: for a replacement contact
    // within one UIEvent. The Rust contact set ignores duplicate starts.
    if (phase == 2) {
        for (UITouch *other in [event touchesForView:self]) {
            if (other.phase == UITouchPhaseBegan)
                [self contacts:[NSSet setWithObject:other] phase:0 event:event];
        }
    }
    if (!_recognized) _translation = [self.pan translationInView:self.window];
    RCPan pan = {
        .x = _translation.x, .y = _translation.y,
        .vx = _releaseVelocity.x, .vy = _releaseVelocity.y,
        .delivery = delivery, .maximumFPS = self.window.windowScene.screen.maximumFramesPerSecond,
        .recognized = _recognized, .rebased = _rebased, .released = _released && phase == 2,
    };
    bool activeContacts = false;
    NSUInteger remaining = touches.count;
    for (UITouch *touch in touches) {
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
        --remaining;
        const RCPan *observation = (phase != 1 || !remaining) && touch.type == UITouchTypeDirect ? &pan : NULL;
        RC_FRAME_EVENT(self.output, "TouchBatch",
                       "phase=%{public}u count=%{public}lu first=%{public}.9f last=%{public}.9f delivery=%{public}.9f",
                       (unsigned)phase, (unsigned long)count, samples[0].timestamp, samples[count-1].timestamp, delivery);
#if defined(RC_SCROLL_PROBE)
        rc_probe_pan(self, touch, observation, phase, samples[count-1].timestamp);
#endif
        activeContacts = rc_touch(self.scene, samples, count, observation, CACurrentMediaTime());
    }
    if (phase == 1) _rebased = NO;
    // The recognizer can report zero before the raw sequence has ended.
    if (phase == 2 && !activeContacts) [self resetObservation];
    if (!_needsFrames) [self setFrameDemand:YES];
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
    [self resetObservation];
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
    _surface.opaque = NO;
    _surface.output = [[RCIOSurface alloc] initWithLayer:_surface.layer];
    if (!_surface.output) {
        NSLog(@"Rechrom failed to create an output surface");
        [self disconnect];
        return;
    }
    [_surface observeInput];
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
    [_surface installFrameSource];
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

- (void)updateGeometry:(BOOL)resume {
    if (_disconnected || !_surface.window.windowScene || CGRectIsEmpty(_surface.bounds)) return;
    RCGeometry g = _surface.geometry;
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
