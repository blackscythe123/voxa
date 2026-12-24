// Spike helper: source register|enable|select|deselect|disable|state|insert <text> [bundle id]
#import <Carbon/Carbon.h>
#import <Foundation/Foundation.h>
#define ID "app.voxa.spike.inputmethod.VoxaSpike"
static TISInputSourceRef find(void) {
    CFArrayRef a = TISCreateInputSourceList((__bridge CFDictionaryRef)@{(__bridge id)kTISPropertyBundleID: @ID}, true);
    return a && CFArrayGetCount(a) ? (TISInputSourceRef)CFArrayGetValueAtIndex(a, 0) : NULL;
}
int main(int c, char **v) {
    @autoreleasepool {
        NSString *what = @(c > 1 ? v[1] : "state");
        if ([what isEqual:@"insert"]) {
            CFMessagePortRef p = CFMessagePortCreateRemote(NULL, CFSTR("app.voxa.spike.insert"));
            NSString *m = [NSString stringWithFormat:@"%@\n%@", c > 3 ? @(v[3]) : @"(no bundle id)", @(v[2])];
            CFDataRef back = NULL;
            SInt32 e = p ? CFMessagePortSendRequest(p, 0, (__bridge CFDataRef)[m dataUsingEncoding:4], 1, 2, kCFRunLoopDefaultMode, &back) : -99;
            printf("insert -> %d %s\n", (int)e, back ? [[NSString alloc] initWithData:(__bridge NSData *)back encoding:4].UTF8String : "");
            return 0;
        }
        OSStatus r = 0;
        if ([what isEqual:@"register"]) r = TISRegisterInputSource((__bridge CFURLRef)[NSURL fileURLWithPath:[@"~/Library/Input Methods/VoxaSpike.app" stringByExpandingTildeInPath]]);
        TISInputSourceRef s = find();
        if (s && [what isEqual:@"enable"]) r = TISEnableInputSource(s);
        if (s && [what isEqual:@"select"]) r = TISSelectInputSource(s);
        if (s && [what isEqual:@"deselect"]) r = TISDeselectInputSource(s);
        if (s && [what isEqual:@"disable"]) r = TISDisableInputSource(s);
        s = find();
        TISInputSourceRef k = TISCopyCurrentKeyboardInputSource();
        printf("%s -> %d | found %d enabled %d selected %d | keyboard: %s\n", what.UTF8String, (int)r, s != NULL,
               s && CFBooleanGetValue(TISGetInputSourceProperty(s, kTISPropertyInputSourceIsEnabled)), s && CFBooleanGetValue(TISGetInputSourceProperty(s, kTISPropertyInputSourceIsSelected)),
               [(__bridge NSString *)TISGetInputSourceProperty(k, kTISPropertyInputSourceID) UTF8String]);
    }
}
