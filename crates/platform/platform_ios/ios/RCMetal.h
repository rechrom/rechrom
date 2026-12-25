#import "RCViewController.h"
#import <QuartzCore/CAMetalLayer.h>

// Owned by RCSurface. Only the main queue changes the layer or scene.
@interface RCMetal : NSObject
- (instancetype)initWithLayer:(CAMetalLayer *)layer;
- (void)resize:(RCGeometry)geometry;
- (void)setActive:(BOOL)active;
- (void)disconnect;
@end

// platform_ios::metal::Frame. Rust supplies the pixel dimensions and pitch.
// Acquire returns one retained MTLBuffer and its CPU mapping for this frame.
typedef struct {
    uint32_t width, height;
    double scale;
    size_t rowBytes;
    uint64_t generation;
    uint32_t *pixels;
    const void *buffer;
} RCMetalFrame;

const void *rc_metal_retain(void *view);
void rc_metal_release(const void *object);
void rc_metal_invalidate(const void *output);
bool rc_metal_acquire(const void *output, RCMetalFrame *frame);

// A successful submit consumes both callbacks. The frame is borrowed only
// during the call. The Metal command retains the buffer until the blit ends.
bool rc_metal_present(const void *output, const RCMetalFrame *frame, uint64_t sequence,
                      void *swap, void *feedback);
void rc_metal_swap(void *swap);
void rc_metal_feedback(void *feedback, double age, double interval);
