#include <Carbon/Carbon.h>
#include <CoreGraphics/CoreGraphics.h>

typedef struct { uint64_t deadline; bool held; } Lease;
typedef enum { Pass, Dismiss, Swallow, Show } Action;

// Only pair a release or a repeat with a Tab down that this lease swallowed.
static Action route(Lease *lease, uint64_t now, bool secure, CGEventType type,
                    int64_t key, CGEventFlags flags, bool repeat) {
    if (secure || now >= lease->deadline) {
        lease->held = false;
        return Dismiss;
    }
    if (type == kCGEventFlagsChanged)
        return flags & kCGEventFlagMaskCommand ? Pass : Dismiss;
    if (key != kVK_Tab) return Pass;
    if (type == kCGEventKeyUp) {
        bool paired = lease->held;
        lease->held = false;
        return paired ? Swallow : Pass;
    }
    if (type != kCGEventKeyDown) return Pass;
    if (repeat) return lease->held ? Swallow : Pass;
    CGEventFlags mods = kCGEventFlagMaskCommand | kCGEventFlagMaskControl |
        kCGEventFlagMaskAlternate | kCGEventFlagMaskShift | kCGEventFlagMaskSecondaryFn;
    lease->held = (flags & mods) == kCGEventFlagMaskCommand;
    return lease->held ? Show : Pass;
}
