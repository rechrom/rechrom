// Only RCMetal accesses this state, under its lock. Return callbacks to the
// caller for delivery after unlocking. No Metal objects or drawable ownership.
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// CAMetalLayer.h:90-111. Reserve one drawable for the screen.
enum { RCMaxPending = 2 };
typedef struct {
    uint64_t sequence;
    void *feedback;
} RCPending;
typedef struct {
    uint64_t generation;
    RCPending pending[RCMaxPending];
    size_t count;
    void *waitingSwap;
} RCFlights;

static inline RCFlights rc_retire(RCFlights *flights) {
    RCFlights retired = *flights;
    *flights = (RCFlights){.generation = retired.generation + 1};
    return retired;
}

static inline bool rc_submit(RCFlights *flights, uint64_t generation,
                             uint64_t sequence, void *feedback) {
    if (generation != flights->generation || flights->count == RCMaxPending) return false;
    flights->pending[flights->count++] = (RCPending){sequence, feedback};
    return true;
}

// Viz admits a single outstanding swap (software_output_device.cc:59-67).
// Only defer its ACK if both drawables still await presentation.
static inline void *rc_gpu_done(RCFlights *flights, uint64_t generation, void *swap) {
    if (generation != flights->generation || flights->count < RCMaxPending) return swap;
    flights->waitingSwap = swap;
    return NULL;
}

// Display assigns a unique sequence per frame. The first presentation,
// failure or skipped-drawable notification consumes its feedback exactly once.
static inline void *rc_take_feedback(RCFlights *flights, uint64_t generation,
                                     uint64_t sequence, void **swap) {
    *swap = NULL;
    if (generation != flights->generation) return NULL;
    for (size_t i = 0; i < flights->count; ++i) {
        RCPending frame = flights->pending[i];
        if (frame.sequence != sequence) continue;
        flights->count--;
        flights->pending[i] = flights->pending[flights->count];
        *swap = flights->waitingSwap;
        flights->waitingSwap = NULL;
        return frame.feedback;
    }
    return NULL;
}
