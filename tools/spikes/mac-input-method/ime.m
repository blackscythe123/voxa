// Spike: Voxa as a macOS palette input method (the kind Apple's own dictation uses).
// It runs next to the user's keyboard and hands text to the text field that has the cursor,
// through the text input system: no Cmd+V, no clipboard, no Accessibility.
//   insert: a message to the port "app.voxa.spike.insert" (see insert below).
// NOT for release as it is: any app can send that message. Voxa would use XPC and check the
// caller's code signature.
#import <Cocoa/Cocoa.h>
#import <InputMethodKit/InputMethodKit.h>

static void note(NSString *s) {
    NSString *p = [NSTemporaryDirectory() stringByAppendingPathComponent:@"voxa-ime-spike.log"];
    FILE *f = fopen(p.fileSystemRepresentation, "a");
    if (f) { fprintf(f, "%s\n", s.UTF8String); fclose(f); }
}

@interface VoxaInputController : IMKInputController
@end
static __weak VoxaInputController *active;

@implementation VoxaInputController
- (void)activateServer:(id)sender {
    active = self;
    note([NSString stringWithFormat:@"active in %@", [sender bundleIdentifier]]);
}
- (void)deactivateServer:(id)sender {
    note([NSString stringWithFormat:@"left %@", [sender bundleIdentifier]]);
    if (active == self) active = nil;
}
@end

// Message: "<bundle id>\n<text>". Answer: "ok", or why nothing was inserted.
static CFDataRef insert(CFMessagePortRef port, SInt32 kind, CFDataRef data, void *info) {
    NSString *m = [[NSString alloc] initWithData:(__bridge NSData *)data encoding:NSUTF8StringEncoding] ?: @"";
    NSRange cut = [m rangeOfString:@"\n"];
    NSString *want = cut.length ? [m substringToIndex:cut.location] : @"", *text = cut.length ? [m substringFromIndex:cut.location + 1] : @"";
    id<IMKTextInput> client = active.client;
    NSString *have = client ? ([client bundleIdentifier] ?: @"(no bundle id)") : @"no text field";
    // Only into the app the text is for: the user may have moved to another one meanwhile.
    BOOL ok = client && text.length && [want isEqual:have];
    // Lengths only: the text itself is never written to a log.
    note([NSString stringWithFormat:@"%@ %lu characters: meant for %@, the cursor is in %@", ok ? @"inserting" : @"refused", (unsigned long)text.length, want, have]);
    if (ok) [client insertText:text replacementRange:NSMakeRange(NSNotFound, NSNotFound)];
    NSString *answer = ok ? @"ok" : [@"the cursor is in " stringByAppendingString:have];
    return CFBridgingRetain([answer dataUsingEncoding:NSUTF8StringEncoding]);
}

int main(void) {
    @autoreleasepool {
        NSDictionary *info = NSBundle.mainBundle.infoDictionary;
        static IMKServer *server;
        server = [[IMKServer alloc] initWithName:info[@"InputMethodConnectionName"] bundleIdentifier:NSBundle.mainBundle.bundleIdentifier];
        note([NSString stringWithFormat:@"started, server %@", server ? @"ok" : @"FAILED"]);
        CFMessagePortRef port = CFMessagePortCreateLocal(NULL, CFSTR("app.voxa.spike.insert"), insert, NULL, NULL);
        note(port ? @"port ok" : @"port FAILED");
        if (port) CFRunLoopAddSource(CFRunLoopGetMain(), CFMessagePortCreateRunLoopSource(NULL, port, 0), kCFRunLoopCommonModes);
        [NSApplication.sharedApplication run];
    }
}
