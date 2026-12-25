#import "RCMetal.h"
#import "RCMetalFlights.h"
#import <Metal/Metal.h>
#include <math.h>

#if defined(RC_SCROLL_PROBE)
// Defined only by the standalone scroll probe. Never inspect pixels in the app.
extern void rc_probe_metal(const char *event, uint64_t sequence, double time,
                           const uint8_t *bgra, size_t width, size_t height,
                           size_t stride, double duration, double scale);
#endif

// Discard old callbacks outside the lock. A late GPU completion still
// returns its own ACK but cannot recycle memory into the new generation.
static void discard(RCFlights retired) {
    for (size_t i = 0; i < retired.count; ++i)
        rc_metal_feedback(retired.pending[i].feedback, -1, 0);
    if (retired.waitingSwap) rc_metal_swap(retired.waitingSwap);
}

@implementation RCMetal {
@public
    id<MTLCommandQueue> queue;
    // Main, Display and Metal callbacks share this state under @synchronized.
    CAMetalLayer *layer;
    RCGeometry geometry;
    BOOL active;
    RCFlights flights;
    id<MTLBuffer> spare;
}

- (instancetype)initWithLayer:(CAMetalLayer *)surface {
    self = [super init];
    if (!self) return nil;
    id<MTLDevice> device = MTLCreateSystemDefaultDevice();
    queue = [device newCommandQueue];
    if (!queue) return nil;
    layer = surface;
    // CAMetalLayer.h:68-88,106-117. Software Renderer writes premultiplied
    // sRGB BGRA into the opaque window. The blit preserves all four bytes.
    layer.device = device;
    layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
    layer.framebufferOnly = NO;
    layer.opaque = YES;
    layer.presentsWithTransaction = NO;
    layer.maximumDrawableCount = RCMaxPending + 1;
    layer.allowsNextDrawableTimeout = YES;
    CGColorSpaceRef srgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!srgb) return nil;
    layer.colorspace = srgb;
    CGColorSpaceRelease(srgb);
    return self;
}

// Caller holds the lock. Include buffer reuse in the same lifecycle change
// as the pending presentations and the drawable size.
- (RCFlights)retire {
    spare = nil;
    return rc_retire(&flights);
}

- (void)resize:(RCGeometry)size {
    RCFlights retired;
    @synchronized (self) {
        RCGeometry old = geometry;
        geometry = size;
        if (old.width == size.width && old.height == size.height && old.scale == size.scale) return;
        retired = [self retire];
        layer.contentsScale = size.scale;
        layer.drawableSize = CGSizeMake(size.width, size.height);
    }
    discard(retired);
}

- (void)setActive:(BOOL)enabled {
    RCFlights retired;
    @synchronized (self) {
        if (active == enabled) return;
        active = enabled;
        retired = [self retire];
    }
    discard(retired);
}

- (void)disconnect {
    RCFlights retired;
    @synchronized (self) {
        active = NO;
        layer = nil;
        retired = [self retire];
    }
    discard(retired);
}
@end

void rc_metal_release(const void *object) {
    if (object) CFRelease(object);
}

void rc_metal_invalidate(const void *output) {
    RCMetal *metal = (__bridge RCMetal *)output;
    if (!metal) return;
    RCFlights retired;
    @synchronized (metal) {
        retired = [metal retire];
    }
    discard(retired);
}

// One Display worker and one swap slot. A buffer becomes writable only
// after the command's completion handler puts it back. Never wait for it.
bool rc_metal_acquire(const void *output, RCMetalFrame *frame) {
    @autoreleasepool {
        RCMetal *metal = (__bridge RCMetal *)output;
        if (!metal || !frame->height || !frame->width ||
            frame->rowBytes < (size_t)frame->width * 4 ||
            frame->rowBytes > metal->queue.device.maxBufferLength / frame->height) return false;
        size_t bytes = frame->rowBytes * frame->height;
        id<MTLBuffer> buffer;
        @synchronized (metal) {
            frame->generation = metal->flights.generation;
            buffer = metal->spare;
            metal->spare = nil;
        }
        if (buffer.length != bytes) {
            buffer = [metal->queue.device newBufferWithLength:bytes options:MTLResourceStorageModeShared];
        }
        frame->pixels = buffer.contents;
        if (!frame->pixels) return false;
        frame->buffer = CFBridgingRetain(buffer);
        return true;
    }
}

// Captured by both handlers. No UIView, scene, drawable or command buffer is
// captured. A skipped drawable can release the block without presenting it.
@interface RCMetalPresentation : NSObject {
@public
    RCMetal *metal;
    uint64_t generation, sequence;
    double interval;
#if defined(RC_SCROLL_PROBE)
    uint32_t width, height;
    double scale;
#endif
}
- (void)copyFinished:(id<MTLCommandBuffer>)command source:(id<MTLBuffer>)source swap:(void *)swap;
- (void)finish:(CFTimeInterval)time;
@end

@implementation RCMetalPresentation
// MTLCommandBuffer.h:282-285,306-310,336-339. Reuse the source when the
// GPU is done reading. The drawable may still be waiting to appear.
- (void)copyFinished:(id<MTLCommandBuffer>)command source:(id<MTLBuffer>)source swap:(void *)swap {
    BOOL success = command.status == MTLCommandBufferStatusCompleted;
    if (!success) [self finish:0];
#if defined(RC_SCROLL_PROBE)
    if (success && command.GPUEndTime > 0) {
        double start = command.GPUStartTime;
        rc_probe_metal("gpuComplete", sequence, command.GPUEndTime, NULL, width, height, 0,
                       start > 0 ? command.GPUEndTime - start : NAN, scale);
    } else {
        rc_probe_metal(success ? "gpuUntimed" : "gpuError", sequence,
                       CACurrentMediaTime(), NULL, width, height, 0, NAN, scale);
    }
#endif
    void *ack;
    @synchronized (metal) {
        if (success && generation == metal->flights.generation) metal->spare = source;
        ack = rc_gpu_done(&metal->flights, generation, swap);
    }
    if (ack) rc_metal_swap(ack);
}

- (void)finish:(CFTimeInterval)time {
    void *feedback, *swap;
    @synchronized (metal) {
        feedback = rc_take_feedback(&metal->flights, generation, sequence, &swap);
    }
    BOOL shown = time > 0 && isfinite(time);
#if defined(RC_SCROLL_PROBE)
    // Keep late display evidence in the trace even after a resize retired
    // the callback. Only the current generation can advance Viz.
    if (shown) {
        rc_probe_metal("presented", sequence, time, NULL, width, height, 0, 0, scale);
    } else if (feedback) {
        rc_probe_metal("skipped", sequence, CACurrentMediaTime(), NULL, 0, 0, 0, NAN, 0);
    }
#endif
    if (!feedback) return;
    // MTLDrawable.h:41-52. Zero denotes a skipped drawable. Use the actual
    // host clock difference, even if the callback arrived several ticks late.
    double age = shown ? CACurrentMediaTime() - time : -1;
    rc_metal_feedback(feedback, age, interval);
    if (swap) rc_metal_swap(swap);
}

- (void)dealloc {
    [self finish:0];
}
@end

bool rc_metal_present(const void *output, const RCMetalFrame *frame, uint64_t sequence,
                      void *swap, void *feedback) {
    @autoreleasepool {
        RCMetal *metal = (__bridge RCMetal *)output;
        id<MTLBuffer> source = (__bridge id<MTLBuffer>)frame->buffer;
        // Copy values used by asynchronous handlers. Rust drops frame on return.
        uint64_t generation = frame->generation;
        uint32_t width = frame->width, height = frame->height;
        size_t stride = frame->rowBytes;
        double scale = frame->scale;
#if defined(RC_SCROLL_PROBE)
        rc_probe_metal("render", sequence, CACurrentMediaTime(), NULL, width, height, 0, 0, scale);
#endif
        CAMetalLayer *layer;
        double interval;
        @synchronized (metal) {
            if (!metal->active || generation != metal->flights.generation ||
                width != metal->geometry.width || height != metal->geometry.height ||
                scale != metal->geometry.scale) return false;
            if (metal->flights.count == RCMaxPending) return false;
            layer = metal->layer;
            // Estimated next refresh only. This is never an elapsed time
            // for input or animation on a variable-refresh display.
            interval = metal->geometry.hz ? 1.0 / metal->geometry.hz : 0;
        }

        // Never hold the lifecycle lock across potentially blocking acquisition.
        id<CAMetalDrawable> drawable = [layer nextDrawable];
        id<MTLTexture> texture = drawable.texture;
        if (!texture || texture.width != width || texture.height != height) return false;
        id<MTLCommandBuffer> command = [metal->queue commandBuffer];
        id<MTLBlitCommandEncoder> blit = [command blitCommandEncoder];
        if (!blit) return false;
        // MTLBlitCommandEncoder.h:70-73. Copy only visible pixels on each row.
        [blit copyFromBuffer:source sourceOffset:0 sourceBytesPerRow:stride
            sourceBytesPerImage:0 sourceSize:MTLSizeMake(width, height, 1)
            toTexture:texture destinationSlice:0 destinationLevel:0
            destinationOrigin:MTLOriginMake(0, 0, 0)];
        [blit endEncoding];

        RCMetalPresentation *ticket = [RCMetalPresentation new];
        ticket->metal = metal;
        ticket->generation = generation;
        ticket->sequence = sequence;
        ticket->interval = interval;
#if defined(RC_SCROLL_PROBE)
        ticket->width = width;
        ticket->height = height;
        ticket->scale = scale;
#endif
        [drawable addPresentedHandler:^(id<MTLDrawable> shown) {
            [ticket finish:shown.presentedTime];
        }];
        [command addCompletedHandler:^(id<MTLCommandBuffer> done) {
            [ticket copyFinished:done source:source swap:swap];
        }];

        // Only one Display submits. Resize, suspension or disconnect could
        // have won while acquiring a drawable. Serialize just the final handoff.
#if defined(RC_SCROLL_PROBE)
        CFTimeInterval submitted = 0;
#endif
        @synchronized (metal) {
            if (!rc_submit(&metal->flights, generation, sequence, feedback)) return false;
            [command presentDrawable:drawable];
#if defined(RC_SCROLL_PROBE)
            submitted = CACurrentMediaTime();
#endif
            [command commit];
        }
#if defined(RC_SCROLL_PROBE)
        rc_probe_metal("submit", sequence, submitted, source.contents, width, height,
                       stride, CACurrentMediaTime() - submitted, scale);
#endif
        return true;
    }
}
