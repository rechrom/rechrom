#import "RCViewController.h"

// All native-to-Rust requests run on the main
// queue. Disconnect clears the view's pointer before consuming the Rust owner.
typedef struct {
    uintptr_t identity;
    double x, y, timestamp;
    float pressure, radius;
    uint8_t phase;
    bool pencil;
} RCSample;
// Timing of the delivered sample, in host seconds and Hz. Coalesced
// samples retain their individual timestamps in RCSample.
typedef struct {
    double time, maximumFPS;
} RCTouchDelivery;
typedef uint8_t RCTextPhase;
enum {
    RCInsert, RCCompositionUpdate, RCCompositionEnd, RCSelect, RCReplace
};
// Matches platform_ios::text_input::TextState. All ranges are UTF-16.
typedef struct {
    uint64_t document[2], node, sequence;
    size_t start, end, markedStart, markedEnd;
    uint8_t keyboard, action;
    bool secure, hideKeyboard;
} RCTextState;
enum { RCDefault, RCEmail, RCURL, RCTel, RCNumeric, RCDecimal, RCSearch };
enum { RCReturn, RCDone, RCGo, RCNext, RCFind, RCSend };
void rc_disconnect(RCScene *);
void rc_geometry(RCScene *, const RCGeometry *, bool resume);
void rc_viewport_inset_bottom(RCScene *, uint32_t pixels);
void rc_focus(RCScene *, bool focused);
void rc_suspend(RCScene *);
void rc_open(RCScene *, const char *url);
bool rc_tick(RCScene *, double modelTime, double mediaNow, double period,
             double estimatedPresentation, bool input, bool waitForOutput, bool animationTick);
typedef struct {
    double start, end, signal;
    uint32_t calls;
    bool timedOut, expired;
} RCFrameWait;
RCFrameWait rc_wait_frame(RCScene *, double modelTime, double deadline, double mediaNow);
// Return the active sequence ID, or zero after the last contact ends.
uint32_t rc_touch(RCScene *, const RCSample *, size_t, const RCTouchDelivery *, double mediaNow);
typedef enum : uint8_t {
    RCTouchGranted, RCTouchPending, RCTouchGrantQueued
} RCTouchArbitration;
bool rc_touch_arbitration(RCScene *, uint32_t startID, RCTouchArbitration, double time);
void rc_cancel_touches(RCScene *);
void rc_text(RCScene *, RCTextPhase, uint64_t, const uint16_t *, size_t, size_t, size_t);
void rc_key(RCScene *, const char *, uint8_t, int32_t, bool, bool);
void rc_run_task(RCScene *, void *task);
void rc_paste_data(void *out, bool html, const uint8_t *, size_t);

// RCSurface itself is the responder. This superclass owns its UIKit
// protocol implementation and never creates a native text control.
@interface RCTextInput : UIView <UITextInput>
@property(nonatomic, assign) RCScene *scene;
@property(nonatomic, strong) UIAccessibilityElement *content;
@property(nonatomic) BOOL active;
- (void)showMenuAt:(CGPoint)point;
@end

RCTextInput *rc_text_client(const void *handle);

@interface RCSurface : RCTextInput
- (RCGeometry)geometryInView:(UIView *)container;
- (void)dispatchTouch:(UITouch *)touch phase:(uint8_t)phase event:(UIEvent *)event;
#if defined(RC_SCROLL_PROBE)
@property(nonatomic, copy) void (^observeFrame)(CADisplayLink *);
#endif
@end

@interface RCGestureWindow (TouchSequence)
- (RCSurface *)surfaceForTouch:(UITouch *)touch event:(UIEvent *)event;
- (void)updateTouchSequence:(uint32_t)startID surface:(RCSurface *)surface;
- (void)didSendArbitration:(RCTouchArbitration)decision startID:(uint32_t)startID;
@end
