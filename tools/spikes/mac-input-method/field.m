// Spike helper: a window with a native text field and a web page's text area. Prints what each holds.
#import <Cocoa/Cocoa.h>
#import <WebKit/WebKit.h>
int main(int c, char **v) {
    @autoreleasepool {
        BOOL web = c > 1 && !strcmp(v[1], "web");
        [NSApplication.sharedApplication setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(200, 200, 420, 160) styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
        w.title = @"Voxa input method test";
        NSTextView *t = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, 420, 160)];
        WKWebView *k = web ? [[WKWebView alloc] initWithFrame:t.frame] : nil;
        w.contentView = web ? k : t;
        if (web) [k loadHTMLString:@"<textarea id=t autofocus style='width:90%;height:90px'></textarea><script>t.focus()</script>" baseURL:nil];
        [w makeKeyAndOrderFront:nil];
        [NSApp activateIgnoringOtherApps:YES];
        [w makeFirstResponder:web ? k : t];
        NSInteger before = NSPasteboard.generalPasteboard.changeCount;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
            void (^done)(id) = ^(id s) { printf("%s field holds: \"%s\" | clipboard touched: %d\n", web ? "web" : "native", [[s description] UTF8String], NSPasteboard.generalPasteboard.changeCount != before); exit(0); };
            if (web) [k evaluateJavaScript:@"t.value" completionHandler:^(id r, NSError *e) { done(r); }]; else done(t.string);
        });
        [NSApp run];
    }
}
