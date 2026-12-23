#import <AppKit/AppKit.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <dlfcn.h>
#include "Tab.h"

static NSWindow *controls;
static NSTextField *status, *last, *counter;
static NSPanel *panel;
static CFMachPortRef tap;
static NSTimer *watch;
static Lease lease;
static unsigned hits;

static bool trusted(bool prompt) {
    NSMutableDictionary *opts = [@{(__bridge id)kAXTrustedCheckOptionPrompt: @(prompt)} mutableCopy];
    if (@available(macOS 27.3, *)) {
        opts[(__bridge id)kAXTrustedCheckOptionTargetBundleIdentifier] =
            (__bridge id)kAXTrustedCheckTargetAllApplications;
    }
    return AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)opts);
}

// Read only. Symbolic hotkey 1 is the forward switcher (docs/reference/vorssaint.md).
static NSString *shortcut(void) {
    bool (*enabled)(int) = dlsym(RTLD_DEFAULT, "CGSIsSymbolicHotKeyEnabled");
    return !enabled ? @"unknown" : enabled(1) ? @"on" : @"off";
}

static bool finderTab(void) {
    for (NSRunningApplication *app in NSWorkspace.sharedWorkspace.runningApplications)
        if ([app.localizedName.lowercaseString isEqual:@"findertab"] ||
            [app.executableURL.lastPathComponent.lowercaseString isEqual:@"findertab"]) return true;
    return false;
}

static void report(NSString *message) {
    last.stringValue = message;
    status.stringValue = [NSString stringWithFormat:
        @"tap=%s  AX(all)=%d  recording=%d  FinderTab=%d  secure=%d  systemCmdTab=%@",
        tap ? "armed" : "off", trusted(false), CGPreflightScreenCaptureAccess(), finderTab(),
        IsSecureEventInputEnabled(), shortcut()];
    printf("%.3f pid=%d %s %s\n", NSDate.date.timeIntervalSince1970, getpid(),
           status.stringValue.UTF8String, message.UTF8String);
    fflush(stdout);
}

static void stop(NSString *reason) {
    if (!tap) return;
    if (CFMachPortIsValid(tap)) CGEventTapEnable(tap, false);
    CFMachPortInvalidate(tap);
    CFRelease(tap);
    tap = NULL;
    [watch invalidate];
    [panel orderOut:nil];
    report([NSString stringWithFormat:@"Stopped: %@, hits=%u", reason, hits]);
}

static CGEventRef handle(CGEventTapProxy proxy, CGEventType type, CGEventRef event, void *info) {
    (void)proxy; (void)info;
    if (type == kCGEventTapDisabledByTimeout || type == kCGEventTapDisabledByUserInput) {
        stop(@"disabled by macOS");
        return event;
    }
    if (!tap || !event) return event;
    Action action = route(&lease, clock_gettime_nsec_np(CLOCK_MONOTONIC), IsSecureEventInputEnabled(),
        type, CGEventGetIntegerValueField(event, kCGKeyboardEventKeycode), CGEventGetFlags(event),
        CGEventGetIntegerValueField(event, kCGKeyboardEventAutorepeat));
    if (action == Show && !trusted(false)) {
        stop(@"lost full Accessibility");
        return event;
    }
    if (action == Show || action == Dismiss) {
        // Keep panel layout and hit logging off the tap callback.
        uint64_t deadline = lease.deadline;
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!tap || lease.deadline != deadline || clock_gettime_nsec_np(CLOCK_MONOTONIC) >= deadline) return;
            if (action == Dismiss || IsSecureEventInputEnabled()) { [panel orderOut:nil]; return; }
            counter.stringValue = [NSString stringWithFormat:@"S4   ⌘Tab   #%u", ++hits];
            [panel orderFrontRegardless];
            report(counter.stringValue);
        });
    }
    return action == Show || action == Swallow ? NULL : event;
}

static void arm(void) {
    if (tap) return;
    if (finderTab() || !trusted(false) || IsSecureEventInputEnabled() || ![shortcut() isEqual:@"on"])
        return report(@"Need FinderTab quit, AX for entire Mac, Secure Input off and system ⌘Tab on");
    CGEventMask mask = CGEventMaskBit(kCGEventKeyDown) | CGEventMaskBit(kCGEventKeyUp) |
                       CGEventMaskBit(kCGEventFlagsChanged);
    tap = CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap, kCGEventTapOptionDefault,
                           mask, handle, NULL);
    if (!tap) return report(@"Tap creation failed");
    CFRunLoopSourceRef source = CFMachPortCreateRunLoopSource(NULL, tap, 0);
    if (!source || !CGEventTapIsEnabled(tap)) {
        if (source) CFRelease(source);
        return stop(@"tap not live");
    }
    hits = 0;
    lease = (Lease){.deadline = clock_gettime_nsec_np(CLOCK_MONOTONIC) + 60 * NSEC_PER_SEC};
    // This particular port expires even if the main run loop stalls, or we stop and re-arm.
    CFMachPortRef port = (CFMachPortRef)CFRetain(tap);
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 60 * NSEC_PER_SEC),
                   dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        CFMachPortInvalidate(port);
        CFRelease(port);
    });
    CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
    CFRelease(source);
    __block bool secure = false;
    watch = [NSTimer timerWithTimeInterval:0.25 repeats:YES block:^(NSTimer *timer) {
        if (!timer.valid || !tap) return;
        if (clock_gettime_nsec_np(CLOCK_MONOTONIC) >= lease.deadline) return stop(@"expired");
        if (!CFMachPortIsValid(tap) || !CGEventTapIsEnabled(tap) || !trusted(false) ||
            finderTab() || ![shortcut() isEqual:@"on"])
            return stop(@"tap or precondition lost");
        bool current = IsSecureEventInputEnabled();
        if (secure != current) {
            secure = current;
            lease.held = false;
            [panel orderOut:nil];
            report(secure ? @"Pass through to macOS" : @"Listening again");
        }
    }];
    [NSRunLoop.mainRunLoop addTimer:watch forMode:NSRunLoopCommonModes];
    report(@"Armed for 60 seconds; release Command to dismiss");
}

// Pin the four foreign fixture IDs while visible. The private route must not
// depend on whether ScreenCaptureKit can rediscover an off-Space window.
static NSRunningApplication *owners[4];
static CGWindowID ids[4];
static NSImageView *images[2][4];
static unsigned generation;

static void pin(void) {
    stop(@"pin");
    ++generation;
    for (int i = 0; i < 4; ++i) {
        owners[i] = nil;
        images[0][i].image = images[1][i].image = nil;
    }
    if (!CGPreflightScreenCaptureAccess()) return report(@"Need Screen Recording; no capture");
    NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, 0));
    NSURL *dir = NSBundle.mainBundle.bundleURL.URLByDeletingLastPathComponent;
    NSURL *fixture = [dir URLByAppendingPathComponent:@"S4Letter.app" isDirectory:YES];
    for (NSRunningApplication *app in [NSRunningApplication runningApplicationsWithBundleIdentifier:@"dev.bip.s4.letter"]) {
        if (![app.bundleURL.path isEqual:fixture.path]) continue;
        for (NSDictionary *w in windows) {
            if ([w[(__bridge id)kCGWindowOwnerPID] intValue] != app.processIdentifier) continue;
            for (int i = 0; i < 4; ++i) {
                NSString *title = [NSString stringWithFormat:@"S4 letter %c", "NMHS"[i]];
                if (![w[(__bridge id)kCGWindowName] isEqual:title]) continue;
                owners[i] = app;
                ids[i] = [w[(__bridge id)kCGWindowNumber] unsignedIntValue];
            }
        }
    }
    int count = 0;
    for (int i = 0; i < 4; ++i) count += owners[i] != nil;
    report([NSString stringWithFormat:@"Pinned %d/4 visible fixtures", count]);
}

static void result(int row, int i, CGImageRef image, NSString *failure) {
    images[row][i].image = image ? [[NSImage alloc] initWithCGImage:image size:NSZeroSize] : nil;
    NSString *outcome = image ? [NSString stringWithFormat:@"%zux%zu (verify letter)",
        CGImageGetWidth(image), CGImageGetHeight(image)] : failure;
    report([NSString stringWithFormat:@"%s %c: %@", row ? "CGS" : "SCK", "NMHS"[i], outcome]);
}

static void capture(bool privateRoute) {
    stop(@"capture");
    if (!privateRoute) ++generation;
    for (int i = 0; i < 4; ++i)
        images[privateRoute][i].image = nil;
    if (!CGPreflightScreenCaptureAccess()) return report(@"No Screen Recording; skip both methods");
    for (int i = 0; i < 4; ++i)
        if (!owners[i] || owners[i].terminated || !ids[i]) return report(@"Pin all four live fixtures first");
    if (privateRoute) {
        uint32_t (*connection)(void) = dlsym(RTLD_DEFAULT, "CGSMainConnectionID");
        CFArrayRef (*readWindow)(uint32_t, CGWindowID *, uint32_t, uint32_t) =
            dlsym(RTLD_DEFAULT, "CGSHWCaptureWindowList");
        if (!connection || !readWindow) return report(@"CGS unavailable");
        const uint32_t bestResolution = 1 << 8, ignoreClipShape = 1 << 11;
        for (int i = 0; i < 4; ++i) {
            if (owners[i].terminated || !CGPreflightScreenCaptureAccess()) return report(@"Fixture or access lost");
            NSArray *frames = CFBridgingRelease(readWindow(connection(), &ids[i], 1, bestResolution | ignoreClipShape));
            CGImageRef frame = (__bridge CGImageRef)frames.firstObject;
            if (frame && CFGetTypeID(frame) != CGImageGetTypeID()) frame = NULL;
            result(1, i, frame, @"no image");
        }
        return;
    }
    unsigned run = generation;
    report(@"SCK: requesting shareable windows");
    [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:NO
        completionHandler:^(SCShareableContent *content, NSError *error) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (generation != run) return;
            if (tap || !CGPreflightScreenCaptureAccess()) return report(@"SCK cancelled: tap armed or access lost");
            if (error) return report([NSString stringWithFormat:@"SCK enumeration error %ld", error.code]);
            for (int i = 0; i < 4; ++i) {
                SCWindow *target = nil;
                for (SCWindow *w in content.windows)
                    if (w.windowID == ids[i] && w.owningApplication.processID == owners[i].processIdentifier) target = w;
                if (!target || owners[i].terminated) { result(0, i, NULL, @"not listed"); continue; }
                SCContentFilter *filter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:target];
                SCStreamConfiguration *config = [SCStreamConfiguration new];
                config.width = 280; config.height = 240;
                config.showsCursor = NO; config.ignoreShadowsSingleWindow = YES;
                [SCScreenshotManager captureImageWithFilter:filter configuration:config
                    completionHandler:^(CGImageRef image, NSError *err) {
                    CGImageRetain(image);
                    dispatch_async(dispatch_get_main_queue(), ^{
                        if (generation == run) result(0, i, image, [NSString stringWithFormat:@"error %ld", err.code]);
                        CGImageRelease(image);
                    });
                }];
            }
        });
    }];
}

@interface Probe : NSObject <NSApplicationDelegate, NSWindowDelegate>
@end
@implementation Probe
- (void)refresh { report(@"Status"); }
- (void)askAX { stop(@"permission"); trusted(true); report(@"Requested AX for entire Mac"); }
- (void)askScreen { stop(@"permission"); CGRequestScreenCaptureAccess(); report(@"Requested Screen Recording"); }
- (void)startTap { arm(); }
- (void)stopTap { stop(@"manual"); }
- (void)pinWindows { pin(); }
- (void)publicShots { capture(false); }
- (void)privateShots { capture(true); }
- (void)windowWillClose:(NSNotification *)note { [NSApp terminate:nil]; }
- (void)applicationWillTerminate:(NSNotification *)note { stop(@"quit"); report(@"Quit"); }
- (void)applicationDidFinishLaunching:(NSNotification *)note {
    controls = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 680, 400)
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable backing:NSBackingStoreBuffered defer:NO];
    controls.delegate = self;
    controls.title = [NSString stringWithFormat:@"Bip S4 • PID %d", getpid()];
    panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0, 0, 280, 60)
        styleMask:NSWindowStyleMaskNonactivatingPanel backing:NSBackingStoreBuffered defer:NO];
    panel.level = NSStatusWindowLevel;
    panel.hidesOnDeactivate = NO;
    panel.ignoresMouseEvents = YES;
    panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorFullScreenAuxiliary;
    NSRect screen = NSScreen.mainScreen.visibleFrame;
    [panel setFrameTopLeftPoint:NSMakePoint(NSMidX(screen) - 140, NSMaxY(screen) - 48)];
    counter = [NSTextField labelWithString:@""];
    counter.font = [NSFont boldSystemFontOfSize:26];
    counter.alignment = NSTextAlignmentCenter;
    panel.contentView = counter;

    status = [NSTextField labelWithString:@""];
    last = [NSTextField labelWithString:@""];
    NSButton *(^button)(NSString *, SEL) = ^(NSString *title, SEL action) {
        return [NSButton buttonWithTitle:title target:self action:action];
    };
    NSGridView *grid = [NSGridView gridViewWithNumberOfColumns:5 rows:3];
    [grid cellAtColumnIndex:0 rowIndex:0].contentView = button(@"Pin visible letters", @selector(pinWindows));
    [grid cellAtColumnIndex:0 rowIndex:1].contentView = button(@"Capture SCK", @selector(publicShots));
    [grid cellAtColumnIndex:0 rowIndex:2].contentView = button(@"Capture CGS", @selector(privateShots));
    for (int i = 0; i < 4; ++i) {
        NSString *title = @[@"N normal", @"M minimized", @"H hidden", @"S other Space"][i];
        [grid cellAtColumnIndex:i+1 rowIndex:0].contentView = [NSTextField labelWithString:title];
        for (int row = 0; row < 2; ++row) {
            NSImageView *view = images[row][i] = [NSImageView new];
            view.imageFrameStyle = NSImageFrameGrayBezel;
            [view.widthAnchor constraintEqualToConstant:110].active = YES;
            [view.heightAnchor constraintEqualToConstant:92].active = YES;
            [grid cellAtColumnIndex:i+1 rowIndex:row+1].contentView = view;
        }
    }
    NSStackView *stack = [NSStackView stackViewWithViews:@[status, last,
        [NSStackView stackViewWithViews:@[button(@"Refresh", @selector(refresh)),
            button(@"Request AX (entire Mac)…", @selector(askAX)), button(@"Request recording…", @selector(askScreen))]],
        [NSStackView stackViewWithViews:@[button(@"Arm ⌘Tab for 60s", @selector(startTap)),
            button(@"Stop", @selector(stopTap)), [NSButton buttonWithTitle:@"Quit" target:NSApp action:@selector(terminate:)]]], grid]];
    stack.orientation = NSUserInterfaceLayoutOrientationVertical;
    controls.contentView = stack;
    [controls center];
    [controls makeKeyAndOrderFront:nil];
    [NSApp activate];
    report([@"Build " stringByAppendingString:[NSBundle.mainBundle objectForInfoDictionaryKey:@"BipCommit"]]);
}
@end

int main(int argc, char **argv) {
    @autoreleasepool {
        if (argc == 2 && !strcmp(argv[1], "--shortcut")) {
            printf("systemCmdTab=%s\n", shortcut().UTF8String);
            return 0;
        }
        __attribute__((objc_precise_lifetime)) Probe *probe = [Probe new];
        NSApplication.sharedApplication.delegate = probe;
        [NSApp run];
    }
    return 0;
}
