// Accessed under RCMetal's lock. Deliver the returned callbacks after unlocking.
#pragma once
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>

// Presentation callbacks may trail drawable reuse. Keep their owners until
// presentation or invalidation, without using their number for flow control.
typedef struct RCPending {
    uint64_t sequence;
    void *feedback;
    struct RCPending *next;
} RCPending;

typedef struct {
    uint64_t generation;
    RCPending *pending;
} RCFlights;

static inline RCFlights rc_retire(RCFlights *flights) {
    RCFlights retired = *flights;
    *flights = (RCFlights){.generation = retired.generation + 1};
    return retired;
}

static inline bool rc_submit(RCFlights *flights, uint64_t generation,
                             uint64_t sequence, void *feedback) {
    if (generation != flights->generation) return false;
    RCPending *entry = malloc(sizeof(*entry));
    if (!entry) return false;
    *entry = (RCPending){sequence, feedback, flights->pending};
    flights->pending = entry;
    return true;
}

static inline void *rc_take_feedback(RCFlights *flights, uint64_t generation,
                                     uint64_t sequence) {
    if (generation != flights->generation) return NULL;
    for (RCPending **link = &flights->pending; *link; link = &(*link)->next) {
        RCPending *entry = *link;
        if (entry->sequence != sequence) continue;
        *link = entry->next;
        void *feedback = entry->feedback;
        free(entry);
        return feedback;
    }
    return NULL;
}
