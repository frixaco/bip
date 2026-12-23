#import <AppKit/AppKit.h>

// One process per letter: hiding H must not hide the other three windows.
int main(int argc, char **argv) {
    @autoreleasepool {
        if (argc != 2 || strlen(argv[1]) != 1 || !strchr("NMHS", argv[1][0])) return 2;
        [NSApplication sharedApplication];
        NSString *letter = @(argv[1]);
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 280, 210)
            styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskMiniaturizable
            backing:NSBackingStoreBuffered defer:NO];
        window.title = [@"S4 letter " stringByAppendingString:letter];
        NSTextField *label = [NSTextField labelWithString:letter];
        label.font = [NSFont boldSystemFontOfSize:128];
        NSStackView *stack = [NSStackView stackViewWithViews:@[label,
            [NSButton buttonWithTitle:@"Hide" target:NSApp action:@selector(hide:)],
            [NSButton buttonWithTitle:@"Quit letter" target:NSApp action:@selector(terminate:)]]];
        stack.orientation = NSUserInterfaceLayoutOrientationVertical;
        stack.spacing = 2;
        window.contentView = stack;
        [window center];
        [window makeKeyAndOrderFront:nil];
        [NSApp run];
    }
    return 0;
}
