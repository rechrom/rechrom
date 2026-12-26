#import "RCOutput.h"

os_log_t rc_frame_log(void) {
    static os_log_t log;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        log = os_log_create("org.rechrom.frames", OS_LOG_CATEGORY_DYNAMIC_TRACING);
    });
    return log;
}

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
