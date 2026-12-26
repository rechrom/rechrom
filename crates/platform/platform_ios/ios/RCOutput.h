#import "RCViewController.h"

// platform_ios::output::Frame. The worker supplies dimensions and a preferred
// pitch. Acquire returns the actual pitch and a retained native write lease.
// Releasing the lease must also handle abandonment before present.
typedef struct {
    uint32_t width, height;
    double scale;
    size_t rowBytes;
    uint64_t generation;
    uint32_t *pixels;
    const void *buffer;
} RCOutputFrame;

@protocol RCOutput <NSObject>
// Main queue
- (void)resize:(RCGeometry)geometry;
- (void)setActive:(BOOL)active;
- (void)disconnect;

// Display worker. Acceptance transfers exactly one feedback callback.
// The frame pointer is borrowed only during the call.
- (void)invalidate;
- (bool)acquireFrame:(RCOutputFrame *)frame;
- (bool)presentFrame:(const RCOutputFrame *)frame sequence:(uint64_t)sequence feedback:(void *)feedback;
@end

const void *rc_output_retain(void *view);
void rc_output_release(const void *object);
void rc_output_invalidate(const void *output);
bool rc_output_acquire(const void *output, RCOutputFrame *frame);
bool rc_output_present(const void *output, const RCOutputFrame *frame, uint64_t sequence,
                       void *feedback);
// NaN means unknown time. A negative age means discarded.
void rc_output_feedback(void *feedback, double age, double interval);

#if defined(RC_SCROLL_PROBE)
// Capture the CPU marker under the write lock. Publish it only if accepted.
typedef void (^RCProbeSubmission)(double time);
RCProbeSubmission rc_probe_iosurface(const RCOutputFrame *frame, uint64_t sequence);
void rc_probe_output(const char *event, uint64_t sequence, double time,
                     const uint8_t *bgra, size_t width, size_t height,
                     size_t stride, double duration, double scale);
#endif
