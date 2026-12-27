#import "RCBridge.h"
#import <objc/runtime.h>
#import <os/log.h>

// UIKitCore 23D8133. Only the Gesture gate is a failure requirement for
// pan recognition. The Touch gate and window notification can clear earlier.
@interface UIGestureRecognizer (RCGate)
- (NSString *)_gateGestureTypeString;
@end

@interface RCGestureWindow ()
- (void)gatePhase:(NSInteger)phase queued:(BOOL)queued;
@end

// Add overrides only on the gate subclass. Preserve UIKit's own callbacks
// for all windows, including windows that do not forward arbitration.
static Method gateCallback(Class gate, SEL selector) {
    Method method = class_getInstanceMethod(UIGestureRecognizer.class, selector);
    if (!method || method != class_getInstanceMethod(gate, selector) ||
        strcmp(method_getTypeEncoding(method), "v32@0:8@16q24")) return NULL;
    return method;
}

static BOOL observeGatePhase(Class gate, Method method, BOOL queued) {
    SEL selector = method_getName(method);
    void (*original)(id, SEL, id, NSInteger) = (void *)method_getImplementation(method);
    IMP observer = imp_implementationWithBlock(^(UIGestureRecognizer *recognizer, id node, NSInteger phase) {
        UIView *view = recognizer.view;
        if ([view isKindOfClass:RCGestureWindow.class] &&
            [[recognizer _gateGestureTypeString] isEqualToString:@"Gesture"]) {
            [(RCGestureWindow *)view gatePhase:phase queued:queued];
        }
        original(recognizer, selector, node, phase);
    });
    if (class_addMethod(gate, selector, observer, method_getTypeEncoding(method))) return YES;
    imp_removeBlock(observer);
    return NO;
}

static BOOL installGateObservers(void) {
    static dispatch_once_t once;
    static BOOL installed;
    dispatch_once(&once, ^{
        Class gate = NSClassFromString(@"_UISystemGestureGateGestureRecognizer");
        Method type = class_getInstanceMethod(gate, @selector(_gateGestureTypeString));
        if (!type || strcmp(method_getTypeEncoding(type), "@16@0:8")) return;
        Method enqueue = gateCallback(gate, NSSelectorFromString(@"gestureNode:didEnqueuePhase:"));
        Method apply = gateCallback(gate, NSSelectorFromString(@"gestureNode:didUpdatePhase:"));
        // Check both callbacks before installing either. Never forward
        // pending if this runtime cannot deliver the matching grant.
        installed = enqueue && apply && observeGatePhase(gate, apply, NO) &&
            observeGatePhase(gate, enqueue, YES);
    });
    return installed;
}

@implementation RCGestureWindow {
    __weak RCSurface *_touchSurface;
    uint32_t _startID;
    BOOL _enabled, _pending, _beforeDown;
}

- (BOOL)enableGestureArbitration {
    if (_enabled) return YES;
    if (!installGateObservers()) {
        os_log_info(OS_LOG_DEFAULT, "Rechrom gesture gate unavailable. Using immediate recognition.");
        return NO;
    }
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(cancelSystemTouches:)
        name:@"_UIWindowSystemGestureStateChangedNotification" object:self];
    _enabled = YES;
    return YES;
}

- (void)cancelSystemTouches:(NSNotification *)note {
    if (![note.userInfo[@"_UIWindowSystemGestureCancellingTouchesUserInfoKey"] boolValue]) return;
    RCScene *scene = _touchSurface.scene;
    if (scene && _startID) rc_cancel_touches(scene);
    [self updateTouchSequence:0 surface:_touchSurface];
}

- (RCSurface *)surfaceForTouch:(UITouch *)touch event:(UIEvent *)event {
    // UIKit may not have assigned the initial hit yet. Never retarget a
    // moving finger just because it crossed a view boundary.
    UIView *hit = touch.view;
    if (!hit && touch.phase == UITouchPhaseBegan)
        hit = [self hitTest:[touch locationInView:self] withEvent:event];
    return [hit isKindOfClass:RCSurface.class] && hit.window == self ? (RCSurface *)hit : nil;
}

- (void)sendEvent:(UIEvent *)event {
    // Both hosts deliver the same batch before UIKit runs its recognizers.
    // A replacement contact must be down before the old one lifts.
    if (event.type == UIEventTypeTouches) {
        static const UITouchPhase phases[] = {
            UITouchPhaseBegan, UITouchPhaseMoved, UITouchPhaseEnded, UITouchPhaseCancelled
        };
        NSSet<UITouch *> *touches = event.allTouches;
        for (uint8_t phase = 0; phase < 4; ++phase) {
            for (UITouch *touch in touches) {
                if (touch.phase != phases[phase]) continue;
                RCSurface *surface = [self surfaceForTouch:touch event:event];
                [surface dispatchTouch:touch phase:phase event:event];
            }
        }
    }
    [super sendEvent:event];
    // A down outside the browser must not arm a later contact.
    _beforeDown = NO;
}

- (void)updateTouchSequence:(uint32_t)startID surface:(RCSurface *)surface {
    if (!_enabled || (startID && startID == _startID)) return;
    _startID = startID;
    _touchSurface = startID ? surface : nil;
    _pending = NO;
    // Preserve a gate decision already queued for this dispatch.
    if (startID && _beforeDown) [self sendArbitration:RCTouchPending];
    _beforeDown = NO;
}

// GFGesturePhase possible = 1, failed = 6. A queued failure unblocks
// new requests. A previously blocked pan waits for the applied failure.
- (void)gatePhase:(NSInteger)phase queued:(BOOL)queued {
    if (!_enabled) return;
    if (!_startID) {
        if (queued) _beforeDown = phase == 1;
        return;
    }

    if (queued && phase == 1 && !_pending) {
        [self sendArbitration:RCTouchPending];
    } else if (phase == 6 && _pending) {
        [self sendArbitration:queued ? RCTouchGrantQueued : RCTouchGranted];
    }
}

- (void)sendArbitration:(RCTouchArbitration)decision {
    RCSurface *surface = _touchSurface;
    uint32_t startID = _startID;
    if (!surface.active || !surface.scene || surface.window != self) return;
    if (!rc_touch_arbitration(surface.scene, startID, decision, CACurrentMediaTime())) return;
    _pending = decision != RCTouchGranted;
    [self didSendArbitration:decision startID:startID];
}

- (void)didSendArbitration:(RCTouchArbitration)decision startID:(uint32_t)startID {
    os_log_debug(OS_LOG_DEFAULT, "Rechrom gesture gate start=%{public}u decision=%{public}u",
                 startID, (unsigned)decision);
}
@end
