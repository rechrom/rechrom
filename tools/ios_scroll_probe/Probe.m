// Standalone entry point. Nothing here is linked by the shipping app.
#import "RCBridge.h"
#import "Reference.h"
#import "Recording.h"
#import <UIKit/UIUpdateActionPhase.h>
#import <UIKit/UIUpdateInfo.h>
#import <UIKit/UIUpdateLink.h>

extern RCScene *rechrom_create(void *, const RCConfiguration *);

@interface RCSurface (ScrollProbe)
@property(nonatomic, readonly) UIPanGestureRecognizer *pan;
@end

@interface ProbeContact : NSObject
@property(nonatomic, strong) UITouch *touch;
@property(nonatomic, strong) UIView *indicator;
@property(nonatomic) uint64_t serial;
@property(nonatomic) NSUInteger slot;
@end
@implementation ProbeContact
@end

@interface ProbeWindow : UIWindow
@property(nonatomic, weak) RCSurface *surface;
@property(nonatomic, weak) UIScrollView *reference;
@property(nonatomic, strong) NSMutableArray<ProbeContact *> *contacts;
@property(nonatomic) uint64_t nextContact, batch;
@property(nonatomic) double lastInput;
@property(nonatomic) Sample idleFrame, idleCommit;
@property(nonatomic) BOOL ready, recording;
- (ProbeContact *)contactForTouch:(UITouch *)touch;
- (void)clearContacts;
@end

static int phaseOf(UITouch *touch) {
    switch (touch.phase) {
        case UITouchPhaseBegan: return 0;
        case UITouchPhaseMoved: return 1;
        case UITouchPhaseEnded: return 2;
        case UITouchPhaseCancelled: return 3;
        default: return -1;
    }
}

// UIKit may consult the recognizer delegate before sendEvent: registers
// the down. Both paths must admit the same hit, in either callback order.
static BOOL hitsViewport(ProbeWindow *window, UITouch *touch, UIEvent *event) {
    UIScrollView *reference = window.reference;
    if (!reference || !window.ready || !window.surface.active || !window.surface.scene) return NO;
    UIView *recipient = touch.view ?: [window hitTest:[touch locationInView:window] withEvent:event];
    return recipient == reference || [recipient isDescendantOfView:reference];
}

// In live mode the ruler sits outside the browser. Mirror just that strip
// into the document for hit testing. Both real pans retain window coordinates.
CGFloat rc_probe_hit_x(CGFloat x) {
    return modeIndex == Online && x < 0 ? -x : x;
}

bool rc_probe_tracks(RCSurface *surface, UITouch *touch) {
    ProbeWindow *window = (ProbeWindow *)surface.window;
    BOOL registered = [window contactForTouch:touch] != nil;
    BOOL admitted = registered || hitsViewport(window, touch, nil);
    record((Sample){.event="panAdmission", .t=CACurrentMediaTime(), .sampleTime=touch.timestamp,
                    .valid=admitted, .flags=registered});
    return admitted;
}

// This hook is immediately adjacent to rc_touch, after coalescing decisions.
void rc_probe_pan(RCSurface *surface, UITouch *touch, const RCPan *pan, uint8_t phase, double sampleTime) {
    ProbeWindow *window = (ProbeWindow *)surface.window;
    ProbeContact *contact = [window contactForTouch:touch];
    if (!contact) return;
    Sample s = {.event="hostPan", .t=pan ? pan->delivery : CACurrentMediaTime(),
                .phase=phase, .contact=contact.serial, .batch=window.batch,
                .sampleTime=sampleTime, .hasPan=pan!=NULL};
    if (pan) {
        s.delivery = pan->delivery;
        s.x = pan->x; s.y = pan->y; s.vx = pan->vx; s.vy = pan->vy;
        s.recognized = pan->recognized; s.rebased = pan->rebased; s.released = pan->released;
        s.refreshHz = pan->maximumFPS;
        s.flags = pan->recognized | (pan->rebased << 1) | (pan->released << 2);
    }
    record(s);
}

@implementation ProbeWindow
- (ProbeContact *)contactForTouch:(UITouch *)touch {
    for (ProbeContact *c in self.contacts) if (c.touch == touch) return c;
    return nil;
}

- (void)addContact:(UITouch *)touch {
    if (!self.contacts.count) {
        // Preserve the last actual pre-touch samples, including after an
        // idle save. Never extrapolate a baseline or log every idle refresh.
        if (!self.recording) {
            if (_idleFrame.event) record(_idleFrame);
            if (_idleCommit.event) record(_idleCommit);
            _idleFrame = _idleCommit = (Sample){0};
        }
        atomic_fetch_add(&gesture, 1);
        self.recording = YES;
        startTrace();
    }
    ProbeContact *c = [ProbeContact new];
    c.serial = ++self.nextContact;
    c.touch = touch;
    NSMutableIndexSet *used = [NSMutableIndexSet indexSet];
    for (ProbeContact *active in self.contacts) [used addIndex:active.slot];
    while ([used containsIndex:c.slot]) c.slot++;
    c.indicator = [[UIView alloc] initWithFrame:CGRectMake(0, 0, 29, 29)];
    c.indicator.userInteractionEnabled = NO;
    c.indicator.accessibilityElementsHidden = YES;
    c.indicator.layer.cornerRadius = 14.5;
    c.indicator.layer.borderWidth = 2;
    c.indicator.layer.borderColor = UIColor.whiteColor.CGColor;
    c.indicator.backgroundColor = rgb(c.slot % 2 ? 0x1774f0 : 0xfb821f, .82);
    [self addSubview:c.indicator];
    [self.contacts addObject:c];
}

- (void)clearContacts {
    for (ProbeContact *c in self.contacts) [c.indicator removeFromSuperview];
    [self.contacts removeAllObjects];
}

- (void)sendEvent:(UIEvent *)event {
    if (event.type != UIEventTypeTouches || !self.surface.scene || !self.surface.active || !self.ready) {
        [super sendEvent:event];
        return;
    }
    double delivery = CACurrentMediaTime();
    // Touch routing belongs to the full-width scroll view. A touch that
    // actually hit RCSurface would already be delivered by UIKit.
    for (UITouch *touch in event.allTouches) {
        if (touch.phase != UITouchPhaseBegan || [self contactForTouch:touch]) continue;
        if (hitsViewport(self, touch, event)) [self addContact:touch];
    }
    if (!self.contacts.count) {
        [super sendEvent:event];
        return;
    }
    ++self.batch;
    self.lastInput = delivery;
    NSMutableSet<UITouch *> *groups[4] = {nil};
    Observation shown = observation();
    NSUInteger remaining = self.contacts.count;
    // Observe original window coordinates. A coalesced UITouch copy is
    // always attributed to its owner's serial, never admitted as a finger.
    for (int phase=0; phase<4; ++phase) {
        for (ProbeContact *c in self.contacts) {
            UITouch *touch = c.touch;
            if (![event.allTouches containsObject:touch] || phaseOf(touch) != phase) continue;
            if (!groups[phase]) groups[phase] = [NSMutableSet set];
            [groups[phase] addObject:touch];
            c.indicator.center = [touch preciseLocationInView:self];
            NSArray *history = phase == 1 ? [event coalescedTouchesForTouch:touch] : nil;
            if (!history.count) history = @[touch];
            if (phase >= 2) --remaining;
            Sample s = {.event="input", .delivery=delivery, .phase=phase, .contact=c.serial,
                        .batchCount=history.count, .batch=self.batch, .touchType=touch.type,
                        .active=remaining, .native=self.reference.contentOffset.y, .rc=shown.y,
                        .sequence=shown.serial};
            for (UITouch *point in history) {
                CGPoint p = [point preciseLocationInView:self];
                s.t = s.sampleTime = point.timestamp;
                s.duration = delivery-point.timestamp;
                s.flags = point == history.lastObject;
                s.x = p.x; s.y = p.y;
                s.pressure = point.maximumPossibleForce > 0 ? point.force / point.maximumPossibleForce : NAN;
                s.radius = point.majorRadius;
                record(s);
            }
            s.event = "contact";
            record(s);
        }
    }

    [super sendEvent:event];
    // UIKit has now delivered the same batch to both independent pans.
    // The browser surface is a sibling of the overlay and did not receive it.
    if (groups[0]) [self.surface touchesBegan:groups[0] withEvent:event];
    if (groups[1]) [self.surface touchesMoved:groups[1] withEvent:event];
    if (groups[2]) [self.surface touchesEnded:groups[2] withEvent:event];
    if (groups[3]) {
        [self.surface touchesCancelled:groups[3] withEvent:event];
        [self clearContacts];
    } else if (groups[2]) {
        for (UITouch *touch in groups[2]) {
            ProbeContact *c = [self contactForTouch:touch];
            [c.indicator removeFromSuperview];
            [self.contacts removeObject:c];
        }
    }
}
@end

@interface ProbeController : UIViewController <UIScrollViewDelegate>
@property(nonatomic, strong) RCViewController *browser;
@property(nonatomic, strong) Reference *page;
@property(nonatomic, strong) UIScrollView *reference;
@property(nonatomic, strong) UILabel *readings, *caption;
@property(nonatomic, strong) UISegmentedControl *sites;
@property(nonatomic, copy) NSString *lastTitle;
@property(nonatomic, strong) CADisplayLink *link;
@property(nonatomic, strong) UIUpdateLink *updates API_AVAILABLE(ios(18.0));
@property(nonatomic) CFTimeInterval lastLabel, geometryTime;
@property(nonatomic) uint64_t checkedSerial;
@property(nonatomic, weak) ProbeWindow *probe;
@end

static NSArray<NSString *> *modes(void) { return @[@"ruler",@"article",@"feed",@"heavy",@"online"]; }

@implementation ProbeController

- (void)openSite {
    NSArray *urls = @[@"https://github.com/rechrom/rechrom",
                      @"https://en.wikipedia.org/wiki/Computer",
                      @"https://www.rfc-editor.org/rfc/rfc9110.html"];
    NSInteger site = self.sites.selectedSegmentIndex;
    self.lastTitle = nil;
    self.caption.text = [NSURL URLWithString:urls[site]].host;
    record((Sample){.event="navigate", .t=CACurrentMediaTime(), .phase=site});
    [self.browser openURL:[NSURL URLWithString:urls[site]]];
}

- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = rgb(0x102236,1);
    NSString *mode = modeIndex == Online ? @"ruler" : modes()[modeIndex];
    self.page = [[Reference alloc] initWithMode:mode rows:rowCount];
    NSURL *profile = [documents() URLByAppendingPathComponent:@"Profile" isDirectory:YES];
    self.browser = [[RCViewController alloc] initWithFactory:rechrom_create profile:profile];
    [self addChildViewController:self.browser];
    [self.view addSubview:self.browser.view];
    [self.browser didMoveToParentViewController:self];

    self.reference = [UIScrollView new];
    self.reference.contentInsetAdjustmentBehavior = UIScrollViewContentInsetAdjustmentNever;
    self.reference.backgroundColor = UIColor.clearColor;
    self.reference.opaque = NO;
    self.reference.showsVerticalScrollIndicator = NO;
    self.reference.showsHorizontalScrollIndicator = NO;
    self.reference.multipleTouchEnabled = YES;
    self.reference.decelerationRate = UIScrollViewDecelerationRateNormal;
    self.reference.scrollsToTop = NO;
    self.reference.scrollEnabled = NO;
    self.reference.delegate = self;
    [self.reference.panGestureRecognizer addTarget:self action:@selector(nativePan:)];
    [self.view addSubview:self.reference];

    self.readings = [UILabel new];
    self.caption = [UILabel new];
    for (UILabel *label in @[self.readings,self.caption]) {
        label.textAlignment = NSTextAlignmentCenter;
        label.textColor = UIColor.whiteColor;
        label.font = [UIFont monospacedDigitSystemFontOfSize:15 weight:UIFontWeightSemibold];
        label.adjustsFontSizeToFitWidth = YES;
        label.backgroundColor = self.view.backgroundColor;
        label.userInteractionEnabled = YES;
        [self.view addSubview:label];
    }
    self.caption.font = [UIFont systemFontOfSize:11 weight:UIFontWeightMedium];
    self.caption.textColor = rgb(0xbdd2e7,1);
    self.readings.text = @"Scroll Probe";
    self.caption.text = @"Checking layout and waiting for a frame…";
    if (!self.page || rechrom_probe_toolbar_height() != Toolbar) {
        self.caption.text = @"Missing fixtures or changed mobile toolbar height";
        return;
    }
    if (modeIndex == Online) {
        self.readings.hidden = YES;
        self.sites = [[UISegmentedControl alloc] initWithItems:@[@"GitHub", @"Wikipedia", @"RFC 9110"]];
        self.sites.overrideUserInterfaceStyle = UIUserInterfaceStyleDark;
        self.sites.selectedSegmentIndex = 0;
        [self.sites addTarget:self action:@selector(openSite) forControlEvents:UIControlEventValueChanged];
        [self.view addSubview:self.sites];
        [self openSite];
        return;
    }
    static dispatch_once_t bands;
    dispatch_once(&bands, ^{ readBands(self.page.sections); });
    NSUserDefaults *args = NSUserDefaults.standardUserDefaults;
    NSString *blocking = rowCount == 384 && [args boolForKey:@"blocking"] ? @"-blocking" : @"";
    NSString *load = rowCount == 384 && [args boolForKey:@"load"] ? @"-loaded" : @"";
    NSURL *url = fixture([NSString stringWithFormat:@"%@-%lu%@%@.html",
                          mode,(unsigned long)rowCount,blocking,load]);
    [self.browser openURL:url];
}

- (void)observe:(ProbeWindow *)window {
    self.probe = window;
    window.contacts = [NSMutableArray array];
    window.reference = self.reference;
    for (UIView *child in self.browser.view.subviews) {
        if ([child isKindOfClass:RCSurface.class]) window.surface = (RCSurface *)child;
    }
    if (!window.surface || !self.page || rechrom_probe_toolbar_height() != Toolbar) {
        self.caption.text = @"Check the browser surface, fixture and toolbar height";
        return;
    }
    // Only the window forwards touches. Exclude even uncovered safe-area
    // slivers and touches that started before the fixture was ready.
    // This observer stays independent of UIScrollView's built-in pan. The
    // shipping recognizer already allows simultaneous, uncancelled delivery.
    UIPanGestureRecognizer *pan = window.surface.pan;
    [window.surface removeGestureRecognizer:pan];
    window.surface.userInteractionEnabled = NO;
    [self.view addGestureRecognizer:pan];
    [pan addTarget:self action:@selector(hostPanAction:)];
    self.link = [CADisplayLink displayLinkWithTarget:self selector:@selector(sampleLink:)];
    self.link.paused = YES;
    float maximum = MAX(30,window.windowScene.screen.maximumFramesPerSecond);
    self.link.preferredFrameRateRange = CAFrameRateRangeMake(30,maximum,maximum);
    [self.link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    if (@available(iOS 18.0, *)) {
        self.updates = [UIUpdateLink updateLinkForView:self.view];
        __weak ProbeController *weakSelf = self;
        if (traceEnabled) {
            [self.updates addActionToPhase:UIUpdateActionPhase.beforeCATransactionCommit
                handler:^(UIUpdateLink *link, UIUpdateInfo *info) {
                    if (!weakSelf.probe.recording) return;
                    record((Sample){.event="beforeCommit", .t=CACurrentMediaTime(),
                                    .sequence=assignedSequence, .model=info.modelTime,
                                    .deadline=info.completionDeadlineTime,
                                    .targetTime=info.estimatedPresentationTime});
                }];
        }
        [self.updates addActionToPhase:UIUpdateActionPhase.afterCATransactionCommit
            handler:^(UIUpdateLink *link, UIUpdateInfo *info) {
                [weakSelf committed:info];
            }];
    }
}

- (Sample)boundsSample:(const char *)event {
    UIScrollView *s = self.reference;
    CGRect rect = [s convertRect:s.bounds toView:self.view.window];
    UIScreen *screen = self.view.window.windowScene.screen;
    return (Sample){.event=event, .t=CACurrentMediaTime(), .x=rect.origin.x, .y=rect.origin.y,
        .width=rect.size.width, .height=rect.size.height, .scale=screen.scale,
        .contentHeight=s.contentSize.height, .target=s.contentSize.height-rect.size.height,
        .rate=s.decelerationRate, .refreshHz=screen.maximumFramesPerSecond,
        .period=1.0/MAX(1, screen.maximumFramesPerSecond)};
}

- (void)viewDidLayoutSubviews {
    [super viewDidLayoutSubviews];
    CGRect area = self.view.safeAreaLayoutGuide.layoutFrame;
    CGFloat scale = self.view.window.windowScene.screen.scale;
    if (scale <= 0 || CGRectIsEmpty(area)) return;
    // Cover the real toolbar with the probe readout. Both layers have the
    // entire safe width. The first content row starts at exactly the same y.
    CGFloat h = floor((area.size.height - Toolbar) * scale) / scale;
    if (rowCount == 13) h = MIN(h, 760);
    if (h <= 0 || area.size.width <= 0) return;
    CGFloat x=area.origin.x, y=area.origin.y, w=area.size.width;
    CGRect viewport = CGRectMake(x, y+Toolbar, w, h);
    if (CGRectEqualToRect(self.reference.frame, viewport)) return;
    CGFloat lane = modeIndex == Online ? 68 : 0;
    self.page.laneWidth = lane;
    self.browser.view.frame = CGRectMake(x+lane, y, w-lane, h+Toolbar);
    self.sites.frame = CGRectMake(x+6, y, w-12, 31);
    self.readings.frame = CGRectMake(x, y, w, 31);
    self.caption.frame = CGRectMake(x, y+31, w, Toolbar-31);
    self.reference.frame = viewport;
    self.reference.contentSize = CGSizeMake(w, rowCount*Row);
    [self.page update:self.reference];
    self.geometryTime = CACurrentMediaTime();
    record([self boundsSample:"bounds"]);
}

- (void)checkLayout:(Observation)o {
    if (self.probe.ready || !o.serial || o.serial == self.checkedSerial) return;
    self.checkedSerial = o.serial;
    Sample area = [self boundsSample:"ready"];
    if (o.time < self.geometryTime || o.width != lround((area.width-self.page.laneWidth)*area.scale) ||
        o.height != lround((area.height+Toolbar)*area.scale) || o.scale != area.scale) return;
    if (modeIndex == Online) {
        // A submitted frame establishes only that the viewport is active.
        // Site titles are observed separately. Do not claim fixture readiness.
        self.probe.ready = YES;
        self.reference.scrollEnabled = YES;
        area.event = "onlineFrame";
        area.sequence = o.serial;
        area.width = o.width/o.scale;
        record(area);
        return;
    }
    BOOL anchor = isfinite(o.anchor) && fabs(o.anchor)*o.scale < .5;
    BOOL flow = isfinite(o.flow) && fabs(o.flow-area.contentHeight)*o.scale < .5;
    record((Sample){.event="layout", .t=area.t, .sequence=o.serial, .target=area.contentHeight,
                    .y=o.flow, .scale=area.scale, .valid=flow});
    record((Sample){.event="anchor", .t=area.t, .sequence=o.serial, .target=0,
                    .y=o.anchor, .scale=area.scale, .valid=anchor});
    BOOL loaded = !modeIndex || (isfinite(o.image) && fabs(o.image)*area.scale < .5);
    if (!anchor || !flow || !loaded || !isfinite(o.y) || fabs(o.y)*o.scale >= .5) {
        self.caption.text = @"Waiting for page height, anchors, images and ruler";
        return;
    }
    area.sequence = o.serial;
    area.valid = 1;
    self.probe.ready = YES;
    self.reference.scrollEnabled = YES;
    record(area);
}

- (Sample)nativeSample:(const char *)event {
    UIScrollView *s = self.reference;
    UIPanGestureRecognizer *pan = s.panGestureRecognizer;
    CGPoint v = [pan velocityInView:self.view.window], t = [pan translationInView:self.view.window];
    Observation o = observation();
    return (Sample){.event=event, .t=CACurrentMediaTime(), .period=lastPeriod,
        .x=s.contentOffset.x, .y=s.contentOffset.y, .native=s.contentOffset.y,
        .rc=o.y, .sequence=o.serial, .valid=isfinite(o.y),
        .vx=v.x, .vy=v.y, .panX=t.x, .panY=t.y, .rate=s.decelerationRate,
        .height=s.bounds.size.height, .width=s.bounds.size.width, .contentHeight=s.contentSize.height,
        .flags=s.dragging | (s.decelerating << 1) | (s.tracking << 2)};
}

- (void)sampleLink:(CADisplayLink *)link {
    [self checkLayout:observation()];
    Sample s = [self nativeSample:"frame"];
    s.display = link.timestamp;
    s.targetTime = link.targetTimestamp;
    s.period = link.targetTimestamp-link.timestamp;
    s.refreshHz = 1./MAX(0.001,s.period);
    ProbeWindow *window = self.probe;
    if (window.recording) record(s);
    else if (window.ready) window.idleFrame = s;
    if (window.recording && !window.contacts.count && s.t-window.lastInput >= 6) {
        window.recording = NO;
        saveRecording("saved");
    }
    if (@available(iOS 18.0, *)) return;
    [self displaySample:s];
}

- (void)committed:(UIUpdateInfo *)info API_AVAILABLE(ios(18.0)) {
    Sample s = [self nativeSample:"commit"];
    s.model = info.modelTime;
    s.deadline = info.completionDeadlineTime;
    s.targetTime = info.estimatedPresentationTime;
    if (self.probe.recording) record(s);
    else if (self.probe.ready) self.probe.idleCommit = s;
    [self displaySample:s];
}

- (void)displaySample:(Sample)s {
    if (!self.probe.ready || s.t-self.lastLabel < 1./30) return;
    self.lastLabel = s.t;
    if (modeIndex == Online) {
        NSString *title = self.probe.surface.content.accessibilityLabel ?: @"";
        if (![self.lastTitle isEqual:title]) {
            self.lastTitle = title;
            NSArray *keys = @[@"rechrom/rechrom", @"Computer - Wikipedia", @"HTTP Semantics"];
            BOOL matched = [title localizedCaseInsensitiveContainsString:keys[self.sites.selectedSegmentIndex]];
            record((Sample){.event="onlineTitle", .t=s.t, .sequence=s.sequence,
                            .phase=self.sites.selectedSegmentIndex, .valid=matched});
        }
        self.caption.text = [NSString stringWithFormat:@"UIKit %.0f   ·   Rechrom submitted #%llu   ·   %@",
                             s.native, s.sequence, title];
        return;
    }
    self.readings.text = isfinite(s.rc)
        ? [NSString stringWithFormat:@"UIKit %.2f    Δ %+.2f    RC %.2f",s.native,s.rc-s.native,s.rc]
        : [NSString stringWithFormat:@"UIKit %.2f     Δ —    RC —",s.native];
    NSString *status = self.reference.dragging ? @"Dragging" :
        self.reference.decelerating ? @"Decelerating" : self.probe.recording ? @"Recording" : @"Ready";
    double dt = self.link.targetTimestamp-self.link.timestamp;
    self.caption.text = [NSString stringWithFormat:@"%@   ·   %@ · submitted   ·   %.0f Hz   ·   %.0f pt/s",
        self.page.mode.capitalizedString,status,dt>0 ? 1./dt : 0,-s.vy];
}

- (void)logPan:(UIPanGestureRecognizer *)pan event:(const char *)event {
    CGPoint t = [pan translationInView:self.view.window], v = [pan velocityInView:self.view.window];
    Sample s = {.event=event, .t=CACurrentMediaTime(), .phase=pan.state, .x=t.x, .y=t.y,
                .vx=v.x, .vy=v.y, .batch=self.probe.batch, .touchType=self.probe.contacts.firstObject.touch.type};
    record(s);
    if (pan == self.probe.surface.pan) {
        s.event = "panVelocity";
        record(s);
    }
}
- (void)nativePan:(UIPanGestureRecognizer *)pan { [self logPan:pan event:"nativePan"]; }
- (void)hostPanAction:(UIPanGestureRecognizer *)pan { [self logPan:pan event:"pan"]; }
- (void)scrollViewDidScroll:(UIScrollView *)scroll {
    [self.page update:scroll];
    record([self nativeSample:"scroll"]);
}
- (void)scrollViewWillBeginDragging:(UIScrollView *)scroll { record([self nativeSample:"drag"]); }
- (void)scrollViewWillEndDragging:(UIScrollView *)scroll withVelocity:(CGPoint)v
             targetContentOffset:(inout CGPoint *)target {
    Sample s = [self nativeSample:"release"];
    s.vx = v.x; s.vy = v.y; s.target = target->y;
    record(s);
}
- (void)scrollViewDidEndDragging:(UIScrollView *)scroll willDecelerate:(BOOL)willDecelerate {
    Sample s = [self nativeSample:"endDrag"];
    s.valid = willDecelerate;
    record(s);
    if (!willDecelerate) record([self nativeSample:"settled"]);
}
- (void)scrollViewWillBeginDecelerating:(UIScrollView *)scroll { record([self nativeSample:"decelerate"]); }
- (void)scrollViewDidEndDecelerating:(UIScrollView *)scroll { record([self nativeSample:"settled"]); }

- (void)setActive:(BOOL)active {
    if (@available(iOS 18.0, *)) self.updates.enabled = active;
    self.link.paused = !active;
    [self.browser setActive:active];
    if (!active) {
        self.probe.idleFrame = self.probe.idleCommit = (Sample){0};
        [self.probe clearContacts];
        self.probe.recording = NO;
        saveRecording("suspend");
    }
}
@end

@interface RechromScene : UIResponder <UIWindowSceneDelegate>
@property(nonatomic, strong) UIWindow *window;
@property(nonatomic, strong) ProbeController *probe;
@end

@implementation RechromScene
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session
        options:(UISceneConnectionOptions *)options {
    ProbeWindow *window = [[ProbeWindow alloc] initWithWindowScene:(UIWindowScene *)scene];
    self.window = window;
    self.probe = [ProbeController new];
    window.rootViewController = self.probe;
    [window makeKeyAndVisible];
    [self.probe observe:window];
}
- (void)sceneDidBecomeActive:(UIScene *)scene { [self.probe setActive:YES]; }
- (void)sceneWillResignActive:(UIScene *)scene { [self.probe setActive:NO]; }
- (void)sceneDidEnterBackground:(UIScene *)scene {
    UIBackgroundTaskIdentifier task = [UIApplication.sharedApplication beginBackgroundTaskWithExpirationHandler:nil];
    saveRecording("background");
    if (task != UIBackgroundTaskInvalid) dispatch_async(writer, ^{
        dispatch_async(dispatch_get_main_queue(), ^{ [UIApplication.sharedApplication endBackgroundTask:task]; });
    });
}
- (void)sceneDidDisconnect:(UIScene *)scene {
    [self.probe.link invalidate];
    [self.probe.browser disconnect];
    saveRecording("disconnect");
    self.probe = nil;
    self.window = nil;
}
@end

@interface ProbeApp : UIResponder <UIApplicationDelegate>
@end
@implementation ProbeApp
- (BOOL)application:(UIApplication *)application didFinishLaunchingWithOptions:(NSDictionary *)options {
    NSUserDefaults *settings = NSUserDefaults.standardUserDefaults;
    modeIndex = [modes() indexOfObject:[settings stringForKey:@"mode"] ?: @"ruler"];
    if (modeIndex == NSNotFound) modeIndex = 0;
    rowCount = [settings integerForKey:@"rows"] == 13 ? 13 : 384;
    return openRecording(settings);
}
@end

int main(int argc, char **argv) {
    @autoreleasepool {
        return UIApplicationMain(argc, argv, nil, NSStringFromClass(ProbeApp.class));
    }
}
