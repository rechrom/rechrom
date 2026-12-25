// Exercise the production iOS ownership transitions without a GPU.
#include "RCMetalFlights.h"
#include <assert.h>

int main(void) {
    RCFlights q = {0};
    int a, b, c, d, first, second;
    void *ack;
    assert(rc_submit(&q, 0, 41, &a));
    assert(rc_gpu_done(&q, 0, &first) == &first);
    assert(rc_submit(&q, 0, 42, &b));
    assert(!rc_submit(&q, 0, 43, &c));
    assert(!rc_gpu_done(&q, 0, &second));

    // Either drawable can retire first. A duplicate cannot release another swap.
    assert(rc_take_feedback(&q, 0, 42, &ack) == &b && ack == &second);
    assert(!rc_take_feedback(&q, 0, 42, &ack) && !ack);
    assert(rc_submit(&q, 0, 43, &c));
    assert(!rc_gpu_done(&q, 0, &first));
    assert(!rc_take_feedback(&q, 0, 42, &ack) && !ack);

    // Invalidate during nextDrawable. An old submission or completion cannot
    // affect a new scene, even if it reused the same sequence numbers.
    RCFlights retired = rc_retire(&q);
    assert(retired.count == 2 && !q.count);
    assert(retired.pending[0].feedback == &a && retired.pending[1].feedback == &c);
    assert(retired.waitingSwap == &first && !q.waitingSwap);
    assert(!rc_submit(&q, 0, 44, &a));
    assert(rc_submit(&q, 1, 41, &d));
    assert(rc_submit(&q, 1, 43, &b));
    assert(!rc_gpu_done(&q, 1, &second));
    assert(rc_gpu_done(&q, 0, &first) == &first);
    assert(!rc_take_feedback(&q, 0, 41, &ack) && !ack);
    assert(rc_take_feedback(&q, 1, 41, &ack) == &d && ack == &second);

    // Presentation or failed read arrives before the completion handler.
    assert(rc_take_feedback(&q, 1, 43, &ack) == &b && !ack);
    assert(rc_gpu_done(&q, 1, &first) == &first);
    assert(!rc_take_feedback(&q, 1, 43, &ack) && !ack);
    assert(!q.count && !q.waitingSwap);
    return 0;
}
