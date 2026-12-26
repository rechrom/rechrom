#import "RCIOSurface.h"
#import <IOSurface/IOSurfaceRef.h>
#import <QuartzCore/QuartzCore.h>
#include <math.h>

// A lease owns its surface while the renderer writes it, while awaiting
// delivery and while installed as the layer's current contents.
@interface RCPixelLease : NSObject {
@public
    IOSurfaceRef surface;
    uint64_t generation;
    bool locked;
    uint64_t sequence;
    void *feedback;
}
- (void)finish:(bool)discarded;
@end

@implementation RCPixelLease
- (void)finish:(bool)discarded {
    void *owner = feedback;
    feedback = NULL;
    if (!owner) return;
#if defined(RC_SCROLL_PROBE)
    rc_probe_output(discarded ? "skipped" : "unavailable", sequence,
                    CACurrentMediaTime(), NULL, 0, 0, 0, NAN, 0);
#endif
    rc_output_feedback(owner, discarded ? -1 : NAN, 0);
}

- (void)dealloc {
    // Renderer may return the lease without ever submitting it.
    if (locked) IOSurfaceUnlock(surface, 0, NULL);
    if (surface) CFRelease(surface);
}
@end

static IOSurfaceRef createSurface(const RCOutputFrame *frame, id colorSpace) CF_RETURNS_RETAINED {
    size_t stride = IOSurfaceAlignProperty(kIOSurfaceBytesPerRow, frame->rowBytes);
    if (stride < (size_t)frame->width * 4 || stride > PTRDIFF_MAX / frame->height) return NULL;
    NSDictionary *properties = @{
        (id)kIOSurfaceWidth: @(frame->width),
        (id)kIOSurfaceHeight: @(frame->height),
        (id)kIOSurfaceBytesPerElement: @4,
        (id)kIOSurfaceBytesPerRow: @(stride),
        (id)kIOSurfacePixelFormat: @((uint32_t)'BGRA'),
    };
    IOSurfaceRef surface = IOSurfaceCreate((__bridge CFDictionaryRef)properties);
    if (surface) IOSurfaceSetValue(surface, kIOSurfaceColorSpace, (__bridge CFTypeRef)colorSpace);
    return surface;
}

@implementation RCIOSurface {
    id _colorSpace; // immutable sRGB property list
    // Main queue only. Keep the previous contents across a resize until
    // the first frame at the new geometry is available.
    CALayer *_layer;
    RCPixelLease *_front;
    // Protected by the output lock. Never render or invoke Rust under it.
    RCGeometry _size;
    uint64_t _generation;
    BOOL _active, _posted;
    // One front image plus two spares per view when idle. The worker and
    // pending delivery can temporarily own additional images.
    RCPixelLease *_spares[2];
    RCPixelLease *_pending;
}

- (instancetype)initWithLayer:(CALayer *)layer {
    self = [super init];
    if (self) {
        _layer = layer;
        CGColorSpaceRef srgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        if (!srgb) return nil;
        _colorSpace = CFBridgingRelease(CGColorSpaceCopyPropertyList(srgb));
        CGColorSpaceRelease(srgb);
        if (!_colorSpace) return nil;
    }
    return self;
}

// Caller holds the lock. A queued drain remains valid and can pick up a
// newer frame. It never captures the old pixels or the callback.
- (RCPixelLease *)retire {
    ++_generation;
    _spares[0] = nil;
    _spares[1] = nil;
    RCPixelLease *old = _pending;
    _pending = nil;
    return old;
}

- (void)resize:(RCGeometry)size {
    RCPixelLease *old;
    @synchronized (self) {
        if (size.width == _size.width && size.height == _size.height &&
            size.scale == _size.scale) return;
        _size = size;
        old = [self retire];
    }
    [old finish:true];
}

- (void)setActive:(BOOL)active {
    RCPixelLease *old;
    @synchronized (self) {
        if (_active == active) return;
        _active = active;
        old = [self retire];
    }
    [old finish:true];
}

- (void)invalidate {
    RCPixelLease *old;
    @synchronized (self) {
        old = [self retire];
    }
    [old finish:true];
}

- (void)disconnect {
    [self setActive:NO];
    _layer.contents = nil;
    _layer = nil;
    _front = nil;
}

// Prefer older images, which have had longer to leave the compositor.
// A superseded submission never reached the layer and gets first priority.
// Dropping our reference to an excess image leaves any system owner intact.
- (void)recycle:(RCPixelLease *)lease delivered:(BOOL)delivered {
    if (!lease) return;
    @synchronized (self) {
        if (!_active || lease->generation != _generation) return;
        if (!delivered) {
            _spares[1] = _spares[0];
            _spares[0] = lease;
        } else if (!_spares[0]) {
            _spares[0] = lease;
        } else if (!_spares[1]) {
            _spares[1] = lease;
        }
    }
}

// Take strong references under the lock, then query the system outside it.
// Only the display worker removes spares or prioritizes a superseded frame.
// The main queue can append a spare or invalidate the entire generation.
- (RCPixelLease *)takeLease:(RCOutputFrame *)frame {
    RCPixelLease *first, *second;
    @synchronized (self) {
        frame->generation = _generation;
        if (frame->width != _size.width || frame->height != _size.height ||
            frame->scale != _size.scale) return nil;
        first = _spares[0];
        second = _spares[1];
    }
    RCPixelLease *lease = first;
    if (!lease || IOSurfaceIsInUse(lease->surface)) {
        lease = second;
        if (!lease || IOSurfaceIsInUse(lease->surface)) return nil;
    }
    @synchronized (self) {
        if (frame->generation != _generation) return nil;
        if (lease == _spares[0]) _spares[0] = _spares[1];
        _spares[1] = nil;
    }
    return lease;
}

- (bool)acquireFrame:(RCOutputFrame *)frame {
    @autoreleasepool {
        if (!frame->width || !frame->height) return false;
        RCPixelLease *lease = [self takeLease:frame];
        if (!lease) {
            // A stale request still needs a mapping of its requested size.
            // Reject it at handoff if the geometry no longer matches.
            lease = [RCPixelLease new];
            lease->generation = frame->generation;
            lease->surface = createSurface(frame, _colorSpace);
            if (!lease->surface) return false;
        }
        IOSurfaceRef surface = lease->surface;
        size_t stride = IOSurfaceGetBytesPerRow(surface);
        if (stride < (size_t)frame->width * 4 ||
            stride > IOSurfaceGetAllocSize(surface) / frame->height) return false;
        if (IOSurfaceLock(surface, 0, NULL) != KERN_SUCCESS) return false;
        lease->locked = true;
        frame->rowBytes = stride;
        frame->pixels = IOSurfaceGetBaseAddress(surface);
        if (!frame->pixels) return false;
        frame->buffer = CFBridgingRetain(lease);
        return true;
    }
}

// Main queue. The swap ACK is independent of this handoff. Core Animation
// can coalesce multiple assignments and provides no drawable timestamp.
- (void)deliverPending {
    [self deliverFromQueue:NO];
}

- (void)deliverFromQueue:(BOOL)queued {
    RCPixelLease *next;
    @synchronized (self) {
        // Pre-commit may drain first. Only the posted task retires its
        // queue slot, so a late frame still has exactly one fallback.
        if (queued) _posted = NO;
        next = _pending;
        _pending = nil;
    }
    if (!next) return;
    RCPixelLease *previous = _front;
    // Join the current transaction or let Core Animation open an implicit
    // one. RCSurface disables the contents action without a per-frame commit.
    _layer.contents = (__bridge id)next->surface;
#if defined(RC_SCROLL_PROBE)
    rc_probe_assigned(next->sequence, CACurrentMediaTime());
#endif
    RC_FRAME_EVENT(self, "LayerAssigned", "sequence=%{public}llu surface=%{public}u",
                   next->sequence, IOSurfaceGetID(next->surface));
    _front = next;
    [self recycle:previous delivered:YES];
    [next finish:false];
}

- (bool)presentFrame:(const RCOutputFrame *)frame sequence:(uint64_t)sequence feedback:(void *)feedback {
    @autoreleasepool {
        RCPixelLease *lease = (__bridge RCPixelLease *)frame->buffer;
#if defined(RC_SCROLL_PROBE)
        // Observe CPU pixels while the write mapping is still valid.
        double now = CACurrentMediaTime();
        rc_probe_output("render", sequence, now, NULL, frame->width, frame->height, 0, 0, frame->scale);
        RCProbeSubmission submitted = rc_probe_iosurface(frame, sequence);
        double handoff;
#endif
        if (IOSurfaceUnlock(lease->surface, 0, NULL) != KERN_SUCCESS) return false;
        lease->locked = false;
        RC_FRAME_EVENT(self, "ImageReady", "sequence=%{public}llu surface=%{public}u",
                       sequence, IOSurfaceGetID(lease->surface));
        RCPixelLease *superseded;
        BOOL post;
        @synchronized (self) {
            if (!_active || frame->generation != _generation || frame->width != _size.width ||
                frame->height != _size.height || frame->scale != _size.scale) return false;
            lease->sequence = sequence;
            lease->feedback = feedback;
            superseded = _pending;
#if defined(RC_SCROLL_PROBE)
            handoff = CACurrentMediaTime();
#endif
            _pending = lease;
            post = !_posted;
            _posted = YES;
        }
        // One main-queue task drains the latest complete image. A busy
        // run loop must not accumulate a backlog of stale scroll positions.
        if (post) dispatch_async(dispatch_get_main_queue(), ^{ [self deliverFromQueue:YES]; });
#if defined(RC_SCROLL_PROBE)
        submitted(handoff);
#endif
        [superseded finish:true];
        [self recycle:superseded delivered:NO];
        return true;
    }
}
@end
