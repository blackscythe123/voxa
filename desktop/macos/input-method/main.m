// "Type for me": Voxa as a macOS palette input method, the kind Apple's own dictation uses. It runs
// next to the user's keyboard and hands a dictation to the text field that has the cursor, through
// the text input system: no Cmd+V, no clipboard, no Accessibility.
//
// Voxa sends it "<bundle id of the app in front>\n<text>" over a socket in the user's private cache
// folder and gets one word back (see answer below). It never sees what the user types: it handles
// no key events. It keeps and logs no text.
#import <Carbon/Carbon.h>
#import <Cocoa/Cocoa.h>
#import <InputMethodKit/InputMethodKit.h>
#import <Security/Security.h>
#import <bsm/libbsm.h>
#import <sys/socket.h>
#import <sys/stat.h>
#import <sys/un.h>

static NSString *const SUFFIX = @".inputmethod.Voxa";
static const NSUInteger LONGEST = 4 * 1024 * 1024;

@interface VoxaInputController : IMKInputController
@end
static __weak VoxaInputController *active;
static NSMutableSet<NSString *> *connected; // apps that have talked to this input method
static NSDate *started; // when this input method started

@implementation VoxaInputController
- (void)activateServer:(id)sender {
    active = self;
    NSString *app = [sender bundleIdentifier];
    if (app) [connected addObject:app];
}
- (void)deactivateServer:(id)sender {
    if (active == self) active = nil;
}
// Every key goes on to the app: nothing the user types is looked at.
- (NSUInteger)recognizedEvents:(id)sender {
    return 0;
}
@end

// Whether the process at the other end is the Voxa this input method belongs to: signed by whoever
// signed this one, with Voxa's bundle id. The same rule as peer_requirement in mac_typing.rs.
static BOOL fromVoxa(int fd, NSString *host) {
    audit_token_t token;
    socklen_t size = sizeof token;
    if (getsockopt(fd, SOL_LOCAL, LOCAL_PEERTOKEN, &token, &size) != 0) return NO;
    SecCodeRef me = NULL, peer = NULL;
    SecRequirementRef mine = NULL, wanted = NULL;
    CFStringRef text = NULL;
    BOOL ok = NO;
    NSDictionary *who = @{(__bridge id)kSecGuestAttributeAudit: [NSData dataWithBytes:&token length:sizeof token]};
    if (SecCodeCopySelf(kSecCSDefaultFlags, &me) == errSecSuccess &&
        SecCodeCopyDesignatedRequirement((SecStaticCodeRef)me, kSecCSDefaultFlags, &mine) == errSecSuccess &&
        SecRequirementCopyString(mine, kSecCSDefaultFlags, &text) == errSecSuccess) {
        NSString *own = [NSString stringWithFormat:@"identifier \"%@\"", NSBundle.mainBundle.bundleIdentifier];
        NSString *theirs = [NSString stringWithFormat:@"identifier \"%@\"", host];
        NSString *rule = (__bridge NSString *)text;
        // Ad hoc signed (a test build): no signer to compare, and anyone can ad hoc sign a program
        // with Voxa's bundle id, so nobody is trusted (it would type into any app for any program).
        if ([rule containsString:@"cdhash"]) rule = nil;
        else if ([rule containsString:own]) rule = [rule stringByReplacingOccurrencesOfString:own withString:theirs];
        else rule = nil;
        ok = rule && SecRequirementCreateWithString((__bridge CFStringRef)rule, kSecCSDefaultFlags, &wanted) == errSecSuccess &&
             SecCodeCopyGuestWithAttributes(NULL, (__bridge CFDictionaryRef)who, kSecCSDefaultFlags, &peer) == errSecSuccess &&
             SecCodeCheckValidity(peer, kSecCSDefaultFlags, wanted) == errSecSuccess;
    }
    if (me) CFRelease(me);
    if (peer) CFRelease(peer);
    if (mine) CFRelease(mine);
    if (wanted) CFRelease(wanted);
    if (text) CFRelease(text);
    return ok;
}

// Whether `app` was already running when this input method started: only such an app can need a
// reconnect. One opened later connects by itself the first time a text field in it gets the cursor.
static BOOL openedBefore(NSString *app) {
    if (!app.length) return NO;
    for (NSRunningApplication *one in [NSRunningApplication runningApplicationsWithBundleIdentifier:app]) {
        if (one.launchDate && [one.launchDate compare:started] == NSOrderedAscending) return YES;
    }
    return NO;
}

// typed: done. elsewhere: the cursor is in another app. nofield: no text field has the cursor.
// new: that, and the app in front hasn't talked to this input method (it was open before it).
static NSString *answer(NSString *message) {
    NSRange cut = [message rangeOfString:@"\n"];
    if (!cut.length) return @"bad";
    NSString *app = [message substringToIndex:cut.location], *text = [message substringFromIndex:cut.location + 1];
    id<IMKTextInput> field = active.client;
    if (!field) return [connected containsObject:app] || !openedBefore(app) ? @"nofield" : @"new";
    // Only into the app the words are for: the user may have moved to another one meanwhile.
    if (!app.length || ![app isEqual:[field bundleIdentifier]]) return [connected containsObject:app] ? @"elsewhere" : @"new";
    if (text.length) [field insertText:text replacementRange:NSMakeRange(NSNotFound, NSNotFound)];
    return @"typed";
}

static void serve(int fd, NSString *host) {
    struct timeval limit = {.tv_sec = 2};
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &limit, sizeof limit);
    setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &limit, sizeof limit);
    __block NSString *reply = @"refused";
    if (fromVoxa(fd, host)) {
        NSMutableData *data = [NSMutableData data];
        char part[65536];
        ssize_t n;
        while ((n = read(fd, part, sizeof part)) > 0 && data.length <= LONGEST) [data appendBytes:part length:(NSUInteger)n];
        // Read to its end, or nothing is typed: never half a dictation.
        NSString *message = n == 0 ? [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding] : nil;
        reply = @"bad";
        if (message) dispatch_sync(dispatch_get_main_queue(), ^{ reply = answer(message); });
    }
    const char *out = reply.UTF8String;
    (void)write(fd, out, strlen(out));
    close(fd);
}

static int listenAt(NSString *host) {
    char folder[PATH_MAX];
    if (!confstr(_CS_DARWIN_USER_CACHE_DIR, folder, sizeof folder)) return -1;
    struct sockaddr_un at = {.sun_family = AF_UNIX};
    NSString *path = [@(folder) stringByAppendingPathComponent:[host stringByAppendingString:@".type"]];
    if (strlcpy(at.sun_path, path.fileSystemRepresentation, sizeof at.sun_path) >= sizeof at.sun_path) return -1;
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) return -1;
    // Another copy already answers there: never take its socket away (it would keep running, unreachable).
    if (connect(fd, (struct sockaddr *)&at, sizeof at) == 0) {
        close(fd);
        return -1;
    }
    close(fd);
    fd = socket(AF_UNIX, SOCK_STREAM, 0);
    unlink(at.sun_path);
    if (fd < 0 || bind(fd, (struct sockaddr *)&at, sizeof at) != 0 || chmod(at.sun_path, 0600) != 0 || listen(fd, 4) != 0) return -1;
    return fd;
}

// `VoxaInput state|enable|select|remove|register <path>`, run by Voxa: do that, then print how far
// macOS has it set up: off, ready (turned on, not selected) or on. A process of its own each time,
// because macOS gives a process one snapshot of the list: Voxa would never see a change made in
// Keyboard settings, nor its own after turning it off.
static int setUp(NSString *what, NSString *path) {
    if ([what isEqual:@"allowed"]) {
        // "off" only when macOS keeps a list of what the user allowed and this isn't on it.
        NSArray *list = CFBridgingRelease(CFPreferencesCopyAppValue(CFSTR("AppleEnabledThirdPartyInputSources"), CFSTR("com.apple.inputsources")));
        BOOL found = ![list isKindOfClass:NSArray.class];
        for (NSDictionary *one in found ? @[] : list) {
            found |= [one isKindOfClass:NSDictionary.class] && [one[@"Bundle ID"] isEqual:NSBundle.mainBundle.bundleIdentifier];
        }
        puts(found ? "on" : "off");
        return 0;
    }
    if ([what isEqual:@"register"]) {
        OSStatus status = path ? TISRegisterInputSource((__bridge CFURLRef)[NSURL fileURLWithPath:path]) : paramErr;
        if (status != noErr) return 1;
    }
    NSDictionary *query = @{(__bridge id)kTISPropertyBundleID: NSBundle.mainBundle.bundleIdentifier};
    CFArrayRef list = TISCreateInputSourceList((__bridge CFDictionaryRef)query, true);
    TISInputSourceRef me = list && CFArrayGetCount(list) ? (TISInputSourceRef)CFArrayGetValueAtIndex(list, 0) : NULL;
    if (!me) {
        puts("off");
        return 0;
    }
    BOOL enabled = CFBooleanGetValue(TISGetInputSourceProperty(me, kTISPropertyInputSourceIsEnabled));
    BOOL selected = CFBooleanGetValue(TISGetInputSourceProperty(me, kTISPropertyInputSourceIsSelected));
    if ([what isEqual:@"enable"] && !enabled) TISEnableInputSource(me);
    if ([what isEqual:@"select"] && enabled && !selected) selected = TISSelectInputSource(me) == noErr;
    if ([what isEqual:@"remove"]) {
        TISDeselectInputSource(me);
        TISDisableInputSource(me);
        enabled = NO;
    }
    puts(!enabled ? "off" : selected ? "on" : "ready");
    return 0;
}

int main(int count, char **words) {
    @autoreleasepool {
        if (count > 1) return setUp(@(words[1]), count > 2 ? @(words[2]) : nil);
        // A caller that hangs up before its answer must not end this process (SO_NOSIGPIPE can't be
        // set on a socket that is already closed at the other end).
        signal(SIGPIPE, SIG_IGN);
        NSString *own = NSBundle.mainBundle.bundleIdentifier;
        if (![own hasSuffix:SUFFIX]) return 1;
        NSString *host = [own substringToIndex:own.length - SUFFIX.length];
        connected = [NSMutableSet set];
        started = [NSDate date];
        static IMKServer *server;
        server = [[IMKServer alloc] initWithName:[NSBundle.mainBundle objectForInfoDictionaryKey:@"InputMethodConnectionName"] bundleIdentifier:own];
        // The server first: a second copy whose server can't start must not touch the socket.
        if (!server) return 1;
        int fd = listenAt(host);
        if (fd < 0) {
            NSLog(@"Voxa input method could not start (server %d, socket %d)", server != nil, fd);
            return 1;
        }
        dispatch_async(dispatch_queue_create("app.voxa.type", DISPATCH_QUEUE_SERIAL), ^{
            for (;;) {
                @autoreleasepool {
                    int peer = accept(fd, NULL, NULL);
                    if (peer >= 0) serve(peer, host);
                    else if (errno != EINTR && errno != ECONNABORTED) sleep(1);
                }
            }
        });
        [NSApplication.sharedApplication run];
    }
}
