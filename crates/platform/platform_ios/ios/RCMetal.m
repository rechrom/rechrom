#import "RCMetal.h"
#import "RCMetalFlights.h"
#import <Metal/Metal.h>
#include <math.h>

#if TARGET_OS_SIMULATOR
// Some Simulator SDKs omit the optional presentation API. Only use it
// when the runtime drawable implements both selectors.
@protocol RCObservableDrawable <MTLDrawable>
@property(nonatomic, readonly) CFTimeInterval presentedTime;
- (void)addPresentedHandler:(MTLDrawablePresentedHandler)block;
@end
#endif

// Discard old callbacks outside the lock. A late GPU completion still
// cannot recycle memory into the new generation.
static void discard(RCFlights retired) {
    while (retired.pending) {
        RCPending *entry = retired.pending;
        retired.pending = entry->next;
        rc_output_feedback(entry->feedback, -1, 0);
        free(entry);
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
- (void)copyFinished:(id<MTLCommandBuffer>)command source:(id<MTLBuffer>)source;
- (void)finish:(CFTimeInterval)time;
@end

@implementation RCMetal {
@public
    id<MTLCommandQueue> queue;
    // Main, Display and Metal callbacks share this state under @synchronized.
    CAMetalLayer *layer;
    RCGeometry geometry;
    BOOL active;
    BOOL linked;
    id<CAMetalDrawable> offered;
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
    // With concurrent UIKit animation, marking the layer opaque caused
    // alternating one- and two-refresh presentation intervals on iPhone
    // 14 Pro. Preserve the BGRA alpha channel without changing the pixels.
    layer.opaque = NO;
    layer.presentsWithTransaction = NO;
    CGColorSpaceRef srgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!srgb) return nil;
    layer.colorspace = srgb;
    CGColorSpaceRelease(srgb);
    return self;
}

// Called once on the main thread, before the Rust scene attaches. A linked
// layer obtains drawables exclusively from its own display link.
- (CAMetalDisplayLink *)newDisplayLink API_AVAILABLE(ios(17.0)) {
    CAMetalDisplayLink *link = [[CAMetalDisplayLink alloc] initWithMetalLayer:layer];
    if (link) {
        linked = YES;
        layer.opaque = YES;
    }
    return link;
}

// The display worker consumes the latest opportunity once. Don't queue
// drawables when a tick has no damage or the renderer falls behind.
- (void)offerDrawable:(id<CAMetalDrawable>)drawable {
    @synchronized (self) {
        offered = active ? drawable : nil;
    }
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
        offered = nil;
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
        offered = nil;
        retired = [self retire];
    }
    discard(retired);
}

- (void)disconnect {
    RCFlights retired;
    @synchronized (self) {
        active = NO;
        offered = nil;
        layer = nil;
        retired = [self retire];
    }
    discard(retired);
}

- (void)invalidate {
    RCFlights retired;
    @synchronized (self) {
        retired = [self retire];
    }
    discard(retired);
}

// One Display worker. A buffer becomes writable only
// after the command's completion handler puts it back. Never wait for it.
- (bool)acquireFrame:(RCOutputFrame *)frame {
    @autoreleasepool {
        if (!frame->height || !frame->width ||
            frame->rowBytes < (size_t)frame->width * 4 ||
            frame->rowBytes > self->queue.device.maxBufferLength / frame->height) return false;
        size_t bytes = frame->rowBytes * frame->height;
        id<MTLBuffer> buffer;
        @synchronized (self) {
            frame->generation = self->flights.generation;
            buffer = self->spare;
            self->spare = nil;
        }
        if (buffer.length != bytes) {
            buffer = [self->queue.device newBufferWithLength:bytes options:MTLResourceStorageModeShared];
        }
        frame->pixels = buffer.contents;
        if (!frame->pixels) return false;
        frame->buffer = CFBridgingRetain(buffer);
        return true;
    }
}

- (bool)presentFrame:(const RCOutputFrame *)frame sequence:(uint64_t)sequence feedback:(void *)feedback {
    @autoreleasepool {
        id<MTLBuffer> source = (__bridge id<MTLBuffer>)frame->buffer;
        // Copy values used by asynchronous handlers. Rust drops frame on return.
        uint64_t generation = frame->generation;
        uint32_t width = frame->width, height = frame->height;
        size_t stride = frame->rowBytes;
        double scale = frame->scale;
#if defined(RC_SCROLL_PROBE)
        rc_probe_output("render", sequence, CACurrentMediaTime(), NULL, width, height, 0, 0, scale);
#endif
        CAMetalLayer *targetLayer = nil;
        id<CAMetalDrawable> drawable = nil;
        double interval;
#if defined(RC_SCROLL_PROBE)
        CFTimeInterval acquireStart = CACurrentMediaTime();
#endif
        @synchronized (self) {
            if (!self->active || generation != self->flights.generation ||
                width != self->geometry.width || height != self->geometry.height ||
                scale != self->geometry.scale) return false;
            if (self->linked) {
                drawable = self->offered;
                self->offered = nil;
                if (!drawable) return false;
            } else {
                targetLayer = self->layer;
            }
            // Estimated next refresh only. This is never an elapsed time
            // for input or animation on a variable-refresh display.
            interval = self->geometry.hz ? 1.0 / self->geometry.hz : 0;
        }

        // Never hold the lifecycle lock across potentially blocking acquisition.
        if (targetLayer) drawable = [targetLayer nextDrawable];
#if defined(RC_SCROLL_PROBE)
        CFTimeInterval acquireDuration = CACurrentMediaTime() - acquireStart;
#endif
        id<MTLTexture> texture = drawable.texture;
        if (!texture || texture.width != width || texture.height != height) return false;
        id<MTLCommandBuffer> command = [self->queue commandBuffer];
        id<MTLBlitCommandEncoder> blit = [command blitCommandEncoder];
        if (!blit) return false;
        // MTLBlitCommandEncoder.h:70-73. Copy only visible pixels on each row.
        [blit copyFromBuffer:source sourceOffset:0 sourceBytesPerRow:stride
            sourceBytesPerImage:0 sourceSize:MTLSizeMake(width, height, 1)
            toTexture:texture destinationSlice:0 destinationLevel:0
            destinationOrigin:MTLOriginMake(0, 0, 0)];
        [blit endEncoding];

        RCMetalPresentation *ticket = [RCMetalPresentation new];
        ticket->metal = self;
        ticket->generation = generation;
        ticket->sequence = sequence;
        ticket->interval = interval;
#if defined(RC_SCROLL_PROBE)
        ticket->width = width;
        ticket->height = height;
        ticket->scale = scale;
#endif
#if TARGET_OS_SIMULATOR
        id<RCObservableDrawable> observable = (id<RCObservableDrawable>)drawable;
        if ([observable respondsToSelector:@selector(addPresentedHandler:)] &&
            [observable respondsToSelector:@selector(presentedTime)]) {
            [observable addPresentedHandler:^(id<MTLDrawable> shown) {
                [ticket finish:((id<RCObservableDrawable>)shown).presentedTime];
            }];
        }
        // Otherwise the ticket retires as unavailable after GPU completion.
        // A completed copy is not evidence of presentation.
#else
        [drawable addPresentedHandler:^(id<MTLDrawable> shown) {
            [ticket finish:shown.presentedTime];
        }];
#endif
        [command addCompletedHandler:^(id<MTLCommandBuffer> done) {
            [ticket copyFinished:done source:source];
        }];

        // Acceptance transfers feedback ownership. After that, retirement
        // can discard the feedback without waiting for a driver commit.
#if defined(RC_SCROLL_PROBE)
        CFTimeInterval submitted = 0;
#endif
        @synchronized (self) {
            if (!rc_submit(&self->flights, generation, sequence, feedback)) return false;
        }
#if defined(RC_SCROLL_PROBE)
        submitted = CACurrentMediaTime();
#endif
        [command presentDrawable:drawable];
        [command commit];
#if defined(RC_SCROLL_PROBE)
        CFTimeInterval committed = CACurrentMediaTime();
        rc_probe_output("submit", sequence, submitted, source.contents, width, height,
                       stride, committed - submitted, scale);
        rc_probe_output("drawable", sequence, acquireStart, NULL, width, height,
                       0, acquireDuration, scale);
#endif
        return true;
    }
}
@end

@implementation RCMetalPresentation
// MTLCommandBuffer.h:282-285,306-310,336-339. Reuse the source when the
// GPU is done reading. The drawable may still be waiting to appear.
- (void)copyFinished:(id<MTLCommandBuffer>)command source:(id<MTLBuffer>)source {
    BOOL success = command.status == MTLCommandBufferStatusCompleted;
    if (!success) [self finish:0];
#if defined(RC_SCROLL_PROBE)
    if (success && command.GPUEndTime > 0) {
        double start = command.GPUStartTime;
        rc_probe_output("gpuComplete", sequence, command.GPUEndTime, NULL, width, height, 0,
                       start > 0 ? command.GPUEndTime - start : NAN, scale);
    } else {
        rc_probe_output(success ? "gpuUntimed" : "gpuError", sequence,
                       CACurrentMediaTime(), NULL, width, height, 0, NAN, scale);
    }
#endif
    @synchronized (metal) {
        if (success && generation == metal->flights.generation) metal->spare = source;
    }
}

- (void)finish:(CFTimeInterval)time {
    void *feedback;
    @synchronized (metal) {
        feedback = rc_take_feedback(&metal->flights, generation, sequence);
    }
    BOOL shown = time > 0 && isfinite(time);
#if defined(RC_SCROLL_PROBE)
    // Keep late display evidence in the trace even after a resize retired
    // the callback. Only the current generation can advance Viz.
    if (shown) {
        rc_probe_output("presented", sequence, time, NULL, width, height, 0, 0, scale);
    } else if (feedback) {
        rc_probe_output(isnan(time) ? "unavailable" : "skipped", sequence,
                       CACurrentMediaTime(), NULL, 0, 0, 0, NAN, 0);
    }
#endif
    if (!feedback) return;
    // MTLDrawable.h:41-52. Zero denotes a skipped drawable. Use the actual
    // host clock difference, even if the callback arrived several ticks late.
    double age = shown ? CACurrentMediaTime() - time : (isnan(time) ? NAN : -1);
    rc_output_feedback(feedback, age, interval);
}

- (void)dealloc {
    // No callback is different from a callback with presentedTime == 0.
    [self finish:NAN];
}
@end
