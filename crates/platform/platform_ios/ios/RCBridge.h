#import "RCViewController.h"

// All native-to-Rust requests except releasing pixel data run on the main
// queue. Disconnect clears the view's pointer before consuming the Rust owner.
typedef struct {
    uintptr_t identity;
    double x, y, age;
    float pressure, radius;
    uint8_t phase;
    bool pencil;
} RCSample;
typedef uint8_t RCTextPhase;
enum {
    RCInsert, RCCompositionStart, RCCompositionUpdate, RCCompositionEnd
};
void rc_disconnect(RCScene *);
void rc_geometry(RCScene *, const RCGeometry *, bool resume);
void rc_focus(RCScene *, bool focused);
void rc_suspend(RCScene *);
void rc_open(RCScene *, const char *url);
void rc_tick(RCScene *, double age, double period);
void rc_touch(RCScene *, const RCSample *);
void rc_cancel_touches(RCScene *);
void rc_text(RCScene *, RCTextPhase, const uint16_t *, size_t, size_t, size_t);
void rc_key(RCScene *, const char *, uint8_t, int32_t, bool, bool);
void rc_run_task(RCScene *, void *task);
void rc_release_frame(void *owner);
void rc_paste_data(void *out, bool html, const uint8_t *, size_t);

@interface RCTextInput : UITextView
@property(nonatomic, assign) RCScene *scene;
- (void)syncText:(NSString *)text selection:(NSRange)selection marked:(BOOL)marked;
- (void)showMenuAt:(CGPoint)point;
@end

@interface RCSurface : UIView
@property(nonatomic, assign) RCScene *scene;
@property(nonatomic, strong) RCTextInput *editor;
@property(nonatomic, strong) UIAccessibilityElement *content;
@property(nonatomic, strong) CADisplayLink *link;
@property(nonatomic) BOOL active;
@property(nonatomic) BOOL requested;
- (RCGeometry)geometry;
@end
