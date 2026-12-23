// SPDX-License-Identifier: GPL-3.0-only
#pragma once
#include <stdint.h>
#include <stdbool.h>

// One per Clutter frame clock. No wakeup is scheduled just to end recovery.
typedef struct {
    int64_t until, last_feedback;
    unsigned remaining, level, good;
} UfRecovery;

static inline void
uf_feedback(UfRecovery *state, int64_t period, int64_t target, int64_t actual)
{
    static const unsigned recovery[] = {4, 16, 60};
    const int64_t timeout = 2000000;
    if (period <= 0 || target <= 0 || actual <= state->last_feedback || actual < target - period / 2)
        return;
    // Expire the escalation level on idle, even when remaining already reached zero.
    if (state->last_feedback && actual - state->last_feedback >= timeout)
        *state = (UfRecovery){0};
    state->last_feedback = actual;
    if (actual - target >= period / 2) {
        state->remaining = recovery[state->level];
        if (state->level < 2)
            state->level++;
        state->until = actual + timeout;
        state->good = 0;
    } else {
        if (state->remaining)
            state->remaining--;
        if (state->level && ++state->good >= 120)
            *state = (UfRecovery){.last_feedback = actual};
    }
}

// Advance dispatch only, keeping Mutter's presentation target and buffer policy.
// Include a refresh-relative minimum margin without summing two safety margins.
static inline int64_t
uf_dispatch(const UfRecovery *state, int64_t now, int64_t wake,
            int64_t target, int64_t period, int64_t margin)
{
    int64_t floor = period / 10;
    if (floor > 1650) floor = 1650;
    if (floor < 800) floor = 800;
    if (floor > period / 4) floor = period / 4;
    if (state->remaining && now < state->until)
        floor = period / 4;
    if (wake <= now || target <= now)
        return now;
    if (floor > margin)
        wake -= floor - margin;
    return wake < now ? now : wake;
}
