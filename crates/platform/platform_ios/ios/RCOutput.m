#import "RCOutput.h"

void rc_output_release(const void *object) {
    if (object) CFRelease(object);
}

void rc_output_invalidate(const void *output) {
    [(__bridge id<RCOutput>)output invalidate];
}

bool rc_output_acquire(const void *output, RCOutputFrame *frame) {
    return [(__bridge id<RCOutput>)output acquireFrame:frame];
}

bool rc_output_present(const void *output, const RCOutputFrame *frame,
                       uint64_t sequence, void *feedback) {
    return [(__bridge id<RCOutput>)output presentFrame:frame sequence:sequence feedback:feedback];
}
