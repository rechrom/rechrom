// Exercise the production iOS ownership transitions without a GPU.
#include "RCMetalFlights.h"
#include <assert.h>

int main(void) {
    RCFlights q = {0};
    int frame[12], replacement;
    // Feedback may trail many submissions. The OS owns drawable capacity.
    for (unsigned i = 0; i < 12; ++i)
        assert(rc_submit(&q, 0, i, &frame[i]));
    for (unsigned i = 0; i < 12; ++i) {
        unsigned j = i * 5 % 12;
        assert(rc_take_feedback(&q, 0, j) == &frame[j]);
        assert(!rc_take_feedback(&q, 0, j));
    }
    assert(!q.pending);

    // Invalidation during acquisition, reuse of a sequence, late callback.
    assert(rc_submit(&q, 0, 43, &frame[0]));
    RCFlights retired = rc_retire(&q);
    assert(!rc_submit(&q, 0, 44, &frame[1]));
    assert(rc_submit(&q, 1, 43, &replacement));
    assert(!rc_take_feedback(&q, 0, 43));
    assert(rc_take_feedback(&retired, 0, 43) == &frame[0]);
    assert(rc_take_feedback(&q, 1, 43) == &replacement);
    assert(!q.pending && !retired.pending);
    return 0;
}
