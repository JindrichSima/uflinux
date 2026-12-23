// SPDX-License-Identifier: GPL-3.0-only
#include "pacing.h"
#include <assert.h>

int main(void)
{
    UfRecovery a = {0}, b = {0};
    uf_feedback(&a, 10000, 0, 10000);
    uf_feedback(&a, 10000, 20000, 0);
    uf_feedback(&a, 10000, 20000, 19000);
    assert(!a.remaining);
    assert(uf_dispatch(&a, 10000, 16000, 20000, 10000, 500) == 15500);
    assert(uf_dispatch(&a, 10000, 16000, 20000, 10000, 1800) == 16000);
    assert(uf_dispatch(&a, 15999, 16000, 20000, 10000, 500) == 15999);
    int64_t now = 20000;
    for (unsigned i = 0; i < 4; i++) {
        uf_feedback(&a, 10000, now - 10000, now);
        assert(a.remaining == (i == 0 ? 4 : i == 1 ? 16 : 60));
        assert(uf_dispatch(&a, 20000, 26000, 30000, 10000, 1000) == 24500);
        assert(uf_dispatch(&b, 20000, 26000, 30000, 10000, 1000) == 26000);
        assert(uf_dispatch(&a, now+2000000, now+2006000, now+2010000, 10000, 1000) == now+2006000);
        unsigned n = a.remaining;
        for (unsigned j = 0; j < n; j++) {
            now += 10000;
            uf_feedback(&a, 10000, now, now);
        }
        now += 10000;
        assert(!a.remaining);
    }
    for (int i = 0; i < 60; i++, now += 10000)
        uf_feedback(&a, 10000, now, now);
    assert(!a.level);
    assert(uf_dispatch(&a, 1000, 2500, 3778, 2778, 0) == 1806);

    // Only valid feedback extends a cluster, independently for each clock.
    uf_feedback(&b, 10000, 10000, 20000);
    uf_feedback(&b, 10000, 2009999, 2019999);
    assert(b.remaining == 16);
    uf_feedback(&b, 10000, 0, 3000000);
    uf_feedback(&b, 10000, 3800000, 3700000);
    uf_feedback(&b, 10000, 10000, 20000);
    assert(b.last_feedback == 2019999 && b.remaining == 16);
    uf_feedback(&b, 10000, 4009999, 4019999);
    assert(b.remaining == 4 && !a.level);
    for (int i = 1; i <= 4; i++)
        uf_feedback(&b, 10000, 4019999+i*10000, 4019999+i*10000);
    assert(!b.remaining && b.level == 1);
    uf_feedback(&b, 10000, 7000000, 7000000);
    assert(!b.level && !b.good && !b.remaining);
    // Active low-rate updates keep the cluster alive past the dispatch deadline.
    uf_feedback(&b, 10000, 7010000, 7020000);
    uf_feedback(&b, 10000, 8500000, 8500000);
    uf_feedback(&b, 10000, 9990000, 10000000);
    assert(b.remaining == 16);
}
