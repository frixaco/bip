#include "Tab.h"
#include <assert.h>
#include <stdio.h>

int main(void) {
    Lease lease = {.deadline = 100};
    CGEventFlags cmd = kCGEventFlagMaskCommand;
    CGEventFlags other[] = {0, cmd | kCGEventFlagMaskControl, cmd | kCGEventFlagMaskShift,
                            cmd | kCGEventFlagMaskAlternate, cmd | kCGEventFlagMaskSecondaryFn};
    for (size_t i = 0; i < sizeof(other)/sizeof(*other); ++i)
        assert(route(&lease, 1, false, kCGEventKeyDown, kVK_Tab, other[i], false) == Pass);
    assert(route(&lease, 2, false, kCGEventKeyDown, kVK_Tab, cmd, true) == Pass);
    for (int i = 0; i < 10; ++i) {
        assert(route(&lease, 3, false, kCGEventKeyDown, kVK_Tab, cmd, false) == Show);
        assert(route(&lease, 4, false, kCGEventKeyDown, kVK_Tab, cmd, true) == Swallow);
        assert(route(&lease, 5, false, kCGEventKeyDown, kVK_ANSI_Q, cmd, false) == Pass);
        assert(route(&lease, 6, false, kCGEventFlagsChanged, kVK_Command, 0, false) == Dismiss);
        assert(route(&lease, 7, false, kCGEventKeyUp, kVK_Tab, 0, false) == Swallow);
        assert(route(&lease, 8, false, kCGEventKeyUp, kVK_Tab, 0, false) == Pass);
    }
    assert(route(&lease, 9, true, kCGEventKeyDown, kVK_Tab, cmd, false) == Dismiss);
    assert(route(&lease, 10, false, kCGEventKeyDown, kVK_Tab, cmd, false) == Show);
    assert(route(&lease, 11, true, kCGEventKeyUp, kVK_Tab, cmd, false) == Dismiss);
    assert(route(&lease, 99, false, kCGEventKeyDown, kVK_Tab, cmd, false) == Show);
    assert(route(&lease, 100, false, kCGEventKeyDown, kVK_Tab, cmd, false) == Dismiss);
    assert(!lease.held);
    puts("Tab routing: modifiers, pairing, repeats, Secure Input and expiry passed");
}
