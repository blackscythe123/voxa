// Spike: Voxa as a macOS palette input method (the kind Apple's own dictation uses).
// It runs next to the user's keyboard and hands text to the text field that has the cursor,
// through the text input system: no Cmd+V, no clipboard, no Accessibility.
//   insert: post the distributed notification "app.voxa.spike.insert" with the text as its object
//   and the bundle id of the app it is for as userInfo["app"].
// NOT for release as it is: any app can post that notification. Voxa would use XPC and check the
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

int main(void) {
    @autoreleasepool {
        NSDictionary *info = NSBundle.mainBundle.infoDictionary;
        static IMKServer *server;
        server = [[IMKServer alloc] initWithName:info[@"InputMethodConnectionName"] bundleIdentifier:NSBundle.mainBundle.bundleIdentifier];
        note([NSString stringWithFormat:@"started, server %@", server ? @"ok" : @"FAILED"]);
        [NSDistributedNotificationCenter.defaultCenter addObserverForName:@"app.voxa.spike.insert" object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *n) {
            id<IMKTextInput> client = active.client;
            // Only into the app the text is for: the user may have moved to another one meanwhile.
            NSString *want = n.userInfo[@"app"] ?: @"", *have = client ? ([client bundleIdentifier] ?: @"(no bundle id)") : @"";
            if (![want isEqual:have]) { note([NSString stringWithFormat:@"refused: meant for %@, the cursor is in %@", want, have]); return; }
            // Lengths only: the text itself is never written to a log.
            note([NSString stringWithFormat:@"insert %lu characters into %@", (unsigned long)[n.object length], client ? [client bundleIdentifier] : @"nothing (no text field has the cursor)"]);
            [client insertText:n.object replacementRange:NSMakeRange(NSNotFound, NSNotFound)];
        }];
        [NSApplication.sharedApplication run];
    }
}
