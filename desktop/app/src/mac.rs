//! macOS: the pieces GPUI does not provide (the `os` module on macOS). Same functions as win.rs.
//!
//! A "window" handle here is the front app's process id carried in the pointer type the shared
//! code uses (`HWND`), except where a function says it takes a GPUI window pointer (an NSView).

#![allow(unexpected_cfgs)] // objc 0.2's macros

use std::ffi::{CStr, c_void};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use cocoa::base::{NO, YES, id, nil};
use cocoa::foundation::{NSAutoreleasePool, NSString};
use objc::{class, msg_send, sel, sel_impl};

pub use crate::common::*;

/// Process id (front app) or NSView pointer (GPUI window), carried as a pointer.
pub type HWND = *mut c_void;

/// macOS has no Segoe Fluent Icons (and its licence forbids bundling it): Microsoft's MIT licensed
/// Fluent UI System Icons, at the same code points (tools/icons/make_mac_font.py).
pub const ICON_FONT: &str = "Voxa Icons";
/// The text font: GPUI's name for the system font (San Francisco). "Segoe UI" fell back to
/// Helvetica, without its bold weights.
pub const UI_FONT: &str = ".SystemUIFont";
/// Fraunces (the "voxa" wordmark), by the family name Core Text gives the bundled file.
pub const BRAND_FONT: &str = "Fraunces";
/// The width of the strip's (transparent) window: at 760 the paused strip filled it, and a longer
/// app name cut off both ends.
pub const STRIP_WIDTH: f32 = 920.;
/// The Voxa window's smallest size: any narrower and rows squeeze their text to a few letters.
pub const WINDOW_MIN: (f32, f32) = (960., 520.);
pub static ICON_FONT_FILE: &[u8] = include_bytes!("../assets/voxa-icons-mac.ttf");

pub const START_AT_LOGIN: &str = "Open at login";
pub const START_AT_LOGIN_LONG: &str = "Open Voxa when I log in";
pub const START_AT_LOGIN_SUB: &str = "Opens quietly in the menu bar when you log in";
pub const MIC_MISSING_HINT: &str = "Plug one in, or choose the built-in one in System Settings, Sound.";
pub const MIC_DENIED_HINT: &str = "Allow Voxa to use the microphone in System Settings, Privacy and Security.";
/// History, under a dictation that wasn't pasted: another app was in front, or macOS doesn't allow
/// Voxa to paste yet.
pub const NOT_PASTED_NOTE: &str = "Voxa couldn't paste it, so it's kept here. Copy it, or paste it where you need it.";
/// The status of a finished dictation: pasted, or copied for the user to paste.
pub const DONE_LABEL: &str = "Done";
pub const SHORTCUT_RULE: &str = "Use Control or Option with a letter, number, Space or F-key";

fn pid(h: HWND) -> i32 {
    h as usize as i32
}

fn ns(s: &str) -> id {
    unsafe { NSString::alloc(nil).init_str(s) }
}

fn rust(s: id) -> String {
    if s.is_null() {
        return String::new();
    }
    unsafe {
        let c: *const std::os::raw::c_char = msg_send![s, UTF8String];
        if c.is_null() { String::new() } else { CStr::from_ptr(c).to_string_lossy().into_owned() }
    }
}

fn app(h: HWND) -> id {
    unsafe { msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid(h)] }
}

fn bundle_id(h: HWND) -> String {
    let a = app(h);
    if a.is_null() { String::new() } else { rust(unsafe { msg_send![a, bundleIdentifier] }) }
}

// ── the app in front ─────────────────────────────────────────────────────

pub fn foreground() -> HWND {
    unsafe {
        let ws: id = msg_send![class!(NSWorkspace), sharedWorkspace];
        let front: id = msg_send![ws, frontmostApplication];
        if front.is_null() {
            return std::ptr::null_mut();
        }
        let p: i32 = msg_send![front, processIdentifier];
        p as usize as HWND
    }
}

pub fn describe(h: HWND) -> String {
    format!("pid {} \"{}\" [{}]", pid(h), app_name(h), bundle_id(h))
}

pub fn exe_path(h: HWND) -> String {
    let a = app(h);
    if a.is_null() {
        return String::new();
    }
    unsafe {
        let url: id = msg_send![a, executableURL];
        if url.is_null() { String::new() } else { rust(msg_send![url, path]) }
    }
}

fn bundle_path(h: HWND) -> String {
    let a = app(h);
    if a.is_null() {
        return String::new();
    }
    unsafe {
        let url: id = msg_send![a, bundleURL];
        if url.is_null() { String::new() } else { rust(msg_send![url, path]) }
    }
}

const BROWSERS: &[(&str, &str)] = &[
    ("com.brave.Browser", "Brave"),
    ("com.google.Chrome", "Chrome"),
    ("com.microsoft.edgemac", "Edge"),
    ("org.mozilla.firefox", "Firefox"),
    ("com.apple.Safari", "Safari"),
    ("company.thebrowser.Browser", "Arc"),
    ("com.vivaldi.Vivaldi", "Vivaldi"),
    ("com.operasoftware.Opera", "Opera"),
];

/// Editors and terminals, by bundle id: (bundle, key used by coding_agent, display name).
const HOSTS: &[(&str, &str, &str)] = &[
    ("com.microsoft.VSCode", "code", "VS Code"),
    ("com.todesktop.230313mzl4w4u92", "cursor", "Cursor"),
    ("com.exafunction.windsurf", "windsurf", "Windsurf"),
    ("com.apple.Terminal", "terminal", "Terminal"),
    ("com.googlecode.iterm2", "iterm2", "iTerm"),
    ("dev.warp.Warp-Stable", "warp", "Warp"),
];

pub fn browser_name(h: HWND) -> Option<String> {
    let b = bundle_id(h);
    BROWSERS.iter().find(|(id, _)| *id == b).map(|(_, n)| n.to_string())
}

pub fn app_name(h: HWND) -> String {
    let b = bundle_id(h);
    if let Some((_, _, n)) = HOSTS.iter().find(|(id, _, _)| *id == b) {
        return n.to_string();
    }
    let a = app(h);
    let name = if a.is_null() { String::new() } else { rust(unsafe { msg_send![a, localizedName] }) };
    if name.is_empty() { "this app".into() } else { name }
}

pub fn icon_owner(h: HWND) -> String {
    browser_name(h).unwrap_or_else(|| app_name(h))
}

/// (pid, key) where key identifies editors and terminals for coding_agent.
pub fn window_process(h: HWND) -> (u32, String) {
    let b = bundle_id(h);
    let key = HOSTS.iter().find(|(id, _, _)| *id == b).map(|(_, k, _)| k.to_string()).unwrap_or_default();
    (pid(h) as u32, key)
}

pub fn is_own_window(h: HWND) -> bool {
    pid(h) as u32 == std::process::id() || {
        let me = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        let exe = exe_path(h);
        !exe.is_empty() && exe == me
    }
}

pub fn give_focus_back(h: HWND) {
    let a = app(h);
    if !a.is_null() {
        // NSApplicationActivateIgnoringOtherApps
        let _: bool = unsafe { msg_send![a, activateWithOptions: 2u64] };
        log(&format!("focus handed back to {}", describe(h)));
    }
}

pub fn switch_to(h: HWND) {
    give_focus_back(h);
    for _ in 0..15 {
        if foreground() == h {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(80));
}

// ── windows (GPUI's NSViews) ─────────────────────────────────────────────

pub fn window_ptr(w: &gpui::Window) -> Option<HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(w).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::AppKit(h)) => Some(h.ns_view.as_ptr() as HWND),
        _ => None,
    }
}

fn ns_window(view: HWND) -> id {
    if view.is_null() {
        return nil;
    }
    unsafe { msg_send![view as id, window] }
}

/// Run `f` on the window from the main loop, after GPUI's current update has ended. AppKit answers
/// ordering a window or setting its appearance at once, by calling GPUI's view (draw, appearance
/// changed) inside the call: made from inside an update, GPUI finds its state still borrowed and
/// logs "RefCell already borrowed". Calls run in the order they were queued.
fn on_window_later(view: HWND, f: impl FnOnce(id) + 'static) {
    #[link(name = "System", kind = "dylib")]
    unsafe extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
    }
    struct Job {
        window: id,
        f: Box<dyn FnOnce(id)>,
    }
    extern "C" fn run(job: *mut c_void) {
        unsafe {
            let job = Box::from_raw(job as *mut Job);
            (job.f)(job.window);
            let _: () = msg_send![job.window, release];
        }
    }
    let w = ns_window(view);
    if w.is_null() {
        return;
    }
    unsafe {
        // Kept alive until the call runs, even if the window closes first.
        let _: id = msg_send![w, retain];
        let job = Box::new(Job { window: w, f: Box::new(f) });
        dispatch_async_f(&raw const _dispatch_main_q, Box::into_raw(job) as *mut c_void, run);
    }
}

/// The strip never has the keyboard. GPUI lets every window become key, so a click on Stop or Paste
/// took the keyboard from the app in front (which stayed in front), and the Cmd+V that followed
/// went to the strip itself. Its buttons work without it: GPUI's view accepts the first click.
fn never_take_keys(w: id) {
    use objc::runtime::{BOOL, Class, Imp, Sel};
    #[link(name = "objc", kind = "dylib")]
    unsafe extern "C" {
        fn class_replaceMethod(class: *mut Class, name: Sel, imp: Imp, types: *const std::os::raw::c_char) -> Option<Imp>;
    }
    extern "C" fn no(_: &objc::runtime::Object, _: Sel) -> BOOL {
        NO
    }
    unsafe {
        // GPUI's panel class: in this process the strip is its only window.
        let class = objc::runtime::object_getClass(w) as *mut Class;
        let imp: Imp = std::mem::transmute(no as extern "C" fn(_, _) -> _);
        class_replaceMethod(class, sel!(canBecomeKeyWindow), imp, c"c@:".as_ptr());
        let can: BOOL = msg_send![w, canBecomeKeyWindow];
        if can != NO {
            log("FAIL the strip can still take the keyboard");
        }
    }
}

/// GPUI already makes the strip a non-activating panel above other windows. Also show it on every
/// Space and over full-screen apps, and keep it when Voxa isn't the active app.
pub fn make_overlay(view: HWND) {
    let w = ns_window(view);
    if w.is_null() {
        return;
    }
    unsafe {
        // canJoinAllSpaces | stationary | ignoresCycle | fullScreenAuxiliary
        let behavior: u64 = 1 | 16 | 64 | 256;
        let _: () = msg_send![w, setCollectionBehavior: behavior];
        let _: () = msg_send![w, setHidesOnDeactivate: NO];
    }
    never_take_keys(w);
    log("overlay set to show on every Space");
}

pub static STRIP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Rebuilding the strip after sleep is Windows-only for now.
pub fn take_woke() -> bool {
    false
}
pub fn place_strip() {}
/// Free disk space; not measured on macOS yet (the low-space note never shows there).
pub fn disk_free_bytes(_path: &std::path::Path) -> Option<u64> {
    None
}
pub fn move_strip(_x: i32, _y: i32, _w: i32, _h: i32) {}
pub fn strip_rect() -> Option<(i32, i32, i32, i32)> {
    None
}

pub fn strip_state() -> String {
    String::new()
}

pub fn strip_visible(show: bool) {
    let view = STRIP.load(std::sync::atomic::Ordering::Relaxed) as HWND;
    on_window_later(view, move |w| {
        unsafe {
            if show {
                let _: () = msg_send![w, orderFrontRegardless];
            } else {
                let _: () = msg_send![w, orderOut: nil];
            }
        }
        log(&format!("strip {}", if show { "shown" } else { "hidden" }));
    });
}

/// The title bar follows the window's appearance (see `window_follows`); nothing to colour here.
pub fn window_caption(_view: HWND, _dark: bool, _caption: u32, _text: u32) {}

/// "Use system setting": the window follows macOS (appearance nil). Light or Dark: the window is
/// held in Aqua or DarkAqua, so its title bar matches Voxa's palette.
pub fn window_follows(view: HWND, system: bool, dark: bool) {
    on_window_later(view, move |w| unsafe {
        let look: id = if system {
            nil
        } else {
            let name = NSString::alloc(nil).init_str(if dark { "NSAppearanceNameDarkAqua" } else { "NSAppearanceNameAqua" });
            msg_send![class!(NSAppearance), appearanceNamed: name]
        };
        let _: () = msg_send![w, setAppearance: look];
    });
}

pub fn bring_to_front(view: HWND) {
    on_window_later(view, |w| unsafe {
        let ns_app: id = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![ns_app, activateIgnoringOtherApps: YES];
        let _: () = msg_send![w, makeKeyAndOrderFront: nil];
    });
}

/// The tray process: menu bar only, never in the Dock or app switcher. Called once GPUI has
/// started, because GPUI makes every app Regular at launch, whatever Info.plist's LSUIElement says.
pub fn stay_out_of_dock() {
    unsafe {
        let ns_app: id = msg_send![class!(NSApplication), sharedApplication];
        let ok: bool = msg_send![ns_app, setActivationPolicy: 1i64]; // Accessory
        if !ok {
            log("FAIL the tray process could not leave the Dock");
        }
    }
}

/// Voxa opened again from Finder, Launchpad or the Dock while it runs: macOS tells the running
/// process instead of starting another, so it asks for the window the way a second launch does.
pub fn watch_reopen(app: &gpui::Application) {
    app.on_reopen(|_| OPEN_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed));
}

/// macOS keeps an app running after its last window closes: end the window process, or it stays
/// in the Dock and the next "Open Voxa" finds a process with no window.
pub fn quit_with_window(cx: &gpui::App) {
    cx.on_window_closed(|cx| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
}

/// The window process shows in the Dock and app switcher while open; the tray process doesn't.
pub fn show_in_dock() {
    unsafe {
        let ns_app: id = msg_send![class!(NSApplication), sharedApplication];
        let _: bool = msg_send![ns_app, setActivationPolicy: 0i64]; // Regular
    }
}

// ── clipboard and paste ──────────────────────────────────────────────────

fn pasteboard_text() -> Option<String> {
    unsafe {
        let pb: id = msg_send![class!(NSPasteboard), generalPasteboard];
        let s: id = msg_send![pb, stringForType: ns("public.utf8-plain-text")];
        if s.is_null() { None } else { Some(rust(s)) }
    }
}

fn set_pasteboard_text(text: Option<&str>) -> bool {
    unsafe {
        let pb: id = msg_send![class!(NSPasteboard), generalPasteboard];
        let _: i64 = msg_send![pb, clearContents];
        match text {
            Some(t) => msg_send![pb, setString: ns(t) forType: ns("public.utf8-plain-text")],
            None => true,
        }
    }
}

/// How many kinds of data the pasteboard holds, and its change count.
fn pasteboard_state() -> (usize, i64) {
    unsafe {
        let pb: id = msg_send![class!(NSPasteboard), generalPasteboard];
        let types: id = msg_send![pb, types];
        let n: usize = if types.is_null() { 0 } else { msg_send![types, count] };
        let count: i64 = msg_send![pb, changeCount];
        (n, count)
    }
}

/// Tell clipboard managers (nspasteboard.org) not to keep what Voxa put there only to paste.
fn mark_transient() {
    unsafe {
        let pb: id = msg_send![class!(NSPasteboard), generalPasteboard];
        let _: bool = msg_send![pb, setString: ns("") forType: ns("org.nspasteboard.TransientType")];
    }
}

/// Paste `text` into the app in front with Cmd+V. With `keep`, the text stays on the clipboard;
/// without, the user's previous clipboard text is put back, unless it held more than text (an
/// image, files: left as the dictation rather than wiped) or something new was copied meanwhile.
pub fn paste_here(text: &str, keep: bool) -> crate::rules::PasteResult {
    use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation};
    use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
    // Not allowed: macOS would drop the keys without a word. The text stays on the clipboard,
    // whatever `keep` says, and nothing is sent.
    let front = foreground();
    if !may_paste_into(front) {
        let copied = set_pasteboard_text(Some(text));
        log(&format!("paste not allowed by macOS into {}: text left on the clipboard ({copied})", describe(front)));
        return if copied { crate::rules::PasteResult::NoAccess } else { crate::rules::PasteResult::Failed };
    }
    let pool = unsafe { NSAutoreleasePool::new(nil) };
    let before = pasteboard_text();
    let (kinds, _) = pasteboard_state();
    // Text comes as a couple of kinds (plain, UTF-8); more means an image, files or rich text.
    let restorable = before.is_some() && kinds <= 3 || kinds == 0;
    if !set_pasteboard_text(Some(text)) {
        log("FAIL could not write the clipboard");
        return crate::rules::PasteResult::Failed;
    }
    if !keep {
        mark_transient();
    }
    let (_, ours) = pasteboard_state();
    let sent = (|| {
        let src = CGEventSource::new(CGEventSourceStateID::HIDSystemState).ok()?;
        const V: u16 = 9; // kVK_ANSI_V
        let down = CGEvent::new_keyboard_event(src.clone(), V, true).ok()?;
        down.set_flags(CGEventFlags::CGEventFlagCommand);
        let up = CGEvent::new_keyboard_event(src, V, false).ok()?;
        up.set_flags(CGEventFlags::CGEventFlagCommand);
        down.post(CGEventTapLocation::HID);
        up.post(CGEventTapLocation::HID);
        Some(())
    })()
    .is_some();
    log(&format!("sent Cmd+V ({sent}) to {}", describe(foreground())));
    if !keep && restorable {
        std::thread::sleep(Duration::from_millis(250));
        if pasteboard_state().1 == ours {
            let restored = set_pasteboard_text(before.as_deref());
            log(&format!("clipboard restored={restored}"));
        } else {
            log("clipboard changed meanwhile: left as it is");
        }
    }
    unsafe {
        let _: () = msg_send![pool, drain];
    }
    if sent { crate::rules::PasteResult::Pasted } else { crate::rules::PasteResult::Failed }
}

/// macOS has no command signal yet: the commands folder is read on the slower fallback tick.
pub fn commands_signal() {}

pub fn commands_signalled() -> bool {
    false
}

// ── the permission to paste ──────────────────────────────────────────────
//
// macOS drops Cmd+V from an app the user hasn't allowed to control others, without an error. Up to
// 27.2 that is one switch, Accessibility. 27.3 split it: "Accessibility" lists only assistive
// apps, everything else is under "System & App Protection Override" and can be allowed for all
// apps or for chosen ones (https://developer.apple.com/news?id=oqng0zjk).

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: core_foundation::dictionary::CFDictionaryRef) -> bool;
}

/// A string constant that only newer versions of macOS have: looked up while running, so Voxa
/// still starts on older ones.
fn newer_constant(name: &CStr) -> Option<core_foundation::string::CFString> {
    use core_foundation::base::TCFType;
    use core_foundation::string::{CFString, CFStringRef};
    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const std::os::raw::c_char) -> *mut c_void;
    }
    const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
    unsafe {
        let at = dlsym(RTLD_DEFAULT, name.as_ptr()) as *const CFStringRef;
        if at.is_null() || (*at).is_null() { None } else { Some(CFString::wrap_under_get_rule(*at)) }
    }
}

/// Whether macOS allows Voxa to control the app `bundle` (None: every app), and with `ask`, let
/// macOS ask the user if it doesn't. Never cached: the user can change it at any time.
fn may_control(bundle: Option<&str>, ask: bool) -> bool {
    use core_foundation::base::TCFType;
    use core_foundation::boolean::CFBoolean;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::CFString;
    let mut options = vec![(CFString::new("AXTrustedCheckOptionPrompt").as_CFType(), CFBoolean::from(ask).as_CFType())];
    // Before 27.3 the switch covers every app and there is no target to name.
    if let (Some(key), Some(all)) = (newer_constant(c"kAXTrustedCheckOptionTargetBundleIdentifier"), newer_constant(c"kAXTrustedCheckTargetAllApplications")) {
        options.push((key.as_CFType(), bundle.map(CFString::new).unwrap_or(all).as_CFType()));
    }
    let options = CFDictionary::from_CFType_pairs(&options);
    unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) }
}

/// Whether Voxa may paste into the app `h`. An app without a bundle id can't be allowed on its
/// own, only with "all apps".
pub fn may_paste_into(h: HWND) -> bool {
    let bundle = bundle_id(h);
    may_control(Some(bundle.as_str()).filter(|b| !b.is_empty()), false)
}

/// Put the text on the clipboard for the user to paste.
pub fn copy_text(text: &str) -> bool {
    set_pasteboard_text(Some(text))
}

/// The user turned "Paste for me" on, or asked for the setting: never at start, never on its own.
/// Before 27.3 macOS adds Voxa to its list when asked; from 27.3 the user adds it with "+" and can
/// choose the apps, so Voxa doesn't ask for every app at once.
pub fn ask_to_paste() {
    if newer_constant(c"kAXTrustedCheckOptionTargetBundleIdentifier").is_none() {
        may_control(None, true);
    }
    open_accessibility_settings();
}

/// Whether Voxa has the permission (from macOS 27.3: for at least one app), without asking for it.
pub fn accessibility_trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

/// What this macOS calls the page in Privacy and Security where Voxa is allowed to paste.
pub fn paste_access_page() -> &'static str {
    if newer_constant(c"kAXTrustedCheckOptionTargetBundleIdentifier").is_some() { "System & App Protection Override" } else { "Accessibility" }
}

/// That page. macOS 27.3 kept its address and gave the new "Accessibility" page another one.
pub fn open_accessibility_settings() {
    open(std::ffi::OsStr::new("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"));
}

/// Whether System Settings is in front (the user has just allowed Voxa there).
pub fn settings_in_front() -> bool {
    bundle_id(foreground()) == "com.apple.systempreferences"
}

// ── SPIKE: the input method (tools/spikes/mac-input-method) ──────────────

type CFRef = *const c_void;
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFMessagePortCreateRemote(allocator: CFRef, name: CFRef) -> CFRef;
    fn CFMessagePortSendRequest(port: CFRef, kind: i32, data: CFRef, send: f64, receive: f64, reply_mode: CFRef, reply: *mut CFRef) -> i32;
    static kCFRunLoopDefaultMode: CFRef;
    fn CFRelease(what: CFRef);
}

/// Ask Voxa's input method to put `text` at the cursor of the app in front. Err: why it didn't.
pub fn insert_with_input_method(text: &str) -> Result<(), String> {
    use core_foundation::base::TCFType;
    use core_foundation::data::CFData;
    use core_foundation::string::CFString;
    let bundle = bundle_id(foreground());
    let message = CFData::from_buffer(format!("{bundle}\n{text}").as_bytes());
    let name = CFString::new("app.voxa.spike.insert");
    let answer = unsafe {
        let port = CFMessagePortCreateRemote(std::ptr::null(), name.as_concrete_TypeRef() as CFRef);
        if port.is_null() {
            return Err("the input method is off".into());
        }
        let mut reply: CFRef = std::ptr::null();
        let status = CFMessagePortSendRequest(port, 0, message.as_concrete_TypeRef() as CFRef, 1.0, 2.0, kCFRunLoopDefaultMode, &mut reply);
        CFRelease(port);
        if status != 0 || reply.is_null() {
            return Err(format!("the input method didn't answer ({status})"));
        }
        String::from_utf8_lossy(CFData::wrap_under_create_rule(reply as _).bytes()).into_owned()
    };
    if answer == "ok" { Ok(()) } else { Err(answer) }
}

// ── which site, which agent ──────────────────────────────────────────────

fn osascript(script: &str) -> Option<String> {
    let out = std::process::Command::new("/usr/bin/osascript").arg("-e").arg(script).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
}

/// The domain in the front browser's address bar (asks the browser via AppleScript; macOS asks
/// the user once per browser). Only the domain is kept.
pub fn domain_of(h: usize) -> Option<String> {
    let b = bundle_id(h as HWND);
    let script = match b.as_str() {
        "com.apple.Safari" => format!("tell application id \"{b}\" to get URL of front document"),
        "org.mozilla.firefox" | "" => return None, // Firefox has no AppleScript URL
        _ if BROWSERS.iter().any(|(id, _)| *id == b) => format!("tell application id \"{b}\" to get URL of active tab of front window"),
        _ => return None,
    };
    url_host(&osascript(&script)?)
}

/// "Claude Code" when a terminal in front is running the claude CLI. (Editors on macOS stay
/// themselves for now: telling their terminal panel from the editor needs Accessibility queries.)
pub fn coding_agent(key: &str, pid: u32) -> Option<(String, String)> {
    let host = HOSTS.iter().find(|(_, k, _)| *k == key)?.2.to_string();
    if !matches!(key, "terminal" | "iterm2" | "warp") {
        return None;
    }
    claude_under(pid).then(|| ("Claude Code".to_string(), host))
}

fn claude_under(root: u32) -> bool {
    let Ok(out) = std::process::Command::new("/bin/ps").args(["-A", "-o", "pid=,ppid=,comm="]).output() else { return false };
    let procs: Vec<(u32, u32, String)> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.collect::<Vec<_>>().join(" ")))
        })
        .collect();
    procs.iter().filter(|(_, _, c)| c.ends_with("/claude") || c == "claude").any(|(p, _, _)| {
        let mut cur = *p;
        for _ in 0..16 {
            match procs.iter().find(|(q, _, _)| *q == cur) {
                Some((_, parent, _)) if *parent == root => return true,
                Some((_, parent, _)) if *parent > 1 && *parent != cur => cur = *parent,
                _ => return false,
            }
        }
        false
    })
}

// ── single instance ──────────────────────────────────────────────────────

fn hold_lock(name: &str) -> bool {
    let dir = crate::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let Ok(f) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(name)) else { return true };
    match f.try_lock() {
        Ok(()) => {
            std::mem::forget(f); // held for the life of the process
            true
        }
        Err(_) => false,
    }
}

/// Another launch asks the running one to show its window by touching `file`.
fn watch_requests(file: &'static str) {
    let path = crate::data_dir().join(file);
    std::thread::spawn(move || {
        let mut last = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let now = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            if now.is_some() && now != last {
                OPEN_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
                last = now;
            }
        }
    });
}

fn request(file: &str) {
    let _ = std::fs::write(crate::data_dir().join(file), format!("{:?}", std::time::SystemTime::now()));
}

pub fn single_instance() -> bool {
    if !hold_lock("voxa.lock") {
        request("open-request");
        return false;
    }
    watch_requests("open-request");
    true
}

pub fn single_window_instance() -> bool {
    if !hold_lock("window.lock") {
        request("window-request");
        return false;
    }
    watch_requests("window-request");
    true
}

// ── open at login ────────────────────────────────────────────────────────

fn launch_agent() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Library/LaunchAgents/app.voxa.desktop.plist")
}

pub fn starts_with_windows() -> bool {
    launch_agent().exists()
}

pub fn set_start_with_windows(on: bool) -> std::io::Result<()> {
    let path = launch_agent();
    if !on {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        };
    }
    let exe = std::env::current_exe()?;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(
        &path,
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>app.voxa.desktop</string>
  <key>ProgramArguments</key><array><string>{}</string><string>--background</string></array>
  <key>RunAtLoad</key><true/>
</dict></plist>
"#,
            exe.display()
        ),
    )
}

// ── playback ─────────────────────────────────────────────────────────────

static PLAYER: Mutex<Option<std::process::Child>> = Mutex::new(None);

pub fn play_audio(path: &Path) -> bool {
    stop_audio();
    match std::process::Command::new("/usr/bin/afplay").arg(path).spawn() {
        Ok(c) => {
            *PLAYER.lock().unwrap() = Some(c);
            true
        }
        Err(_) => false,
    }
}

pub fn stop_audio() {
    if let Some(mut c) = PLAYER.lock().unwrap().take() {
        let _ = c.kill();
    }
}

// ── opening things ───────────────────────────────────────────────────────

pub fn reveal(path: &Path) {
    let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(path).spawn();
}

pub fn open(target: &std::ffi::OsStr) {
    let _ = std::process::Command::new("/usr/bin/open").arg(target).spawn();
}

// ── updates (crate::update): macOS only notifies, it never installs ──────

pub fn idle_ms() -> u64 {
    0
}

pub fn strip_shown() -> bool {
    false
}

pub fn session_locked() -> bool {
    false
}

pub fn window_process_running() -> bool {
    false
}

pub fn process_running(_exe: &str) -> bool {
    false
}

pub fn spawn_detached(_program: &std::path::Path, _args: &[String]) -> std::io::Result<()> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "macOS updates are installed by the user"))
}

/// The running app's designated requirement ("designated => ..."), read with codesign. None
/// when not running from a signed bundle.
pub fn designated_requirement() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    // .../Voxa.app/Contents/MacOS/Voxa -> .../Voxa.app
    let app = exe.parent()?.parent()?.parent()?.to_path_buf();
    let out = std::process::Command::new("/usr/bin/codesign").arg("-d").arg("-r-").arg(&app).output().ok()?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    text.lines().find(|l| l.starts_with("designated =>")).map(|l| l.trim().to_string())
}

pub fn open_mic_privacy() {
    open(std::ffi::OsStr::new("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"));
}

pub fn open_sound_settings() {
    open(std::ffi::OsStr::new("x-apple.systempreferences:com.apple.preference.sound"));
}

// ── app icons ────────────────────────────────────────────────────────────

/// Save an app's real icon (64 px PNG), once per app.
pub fn cache_app_icon(h: HWND, app: String) {
    let out = icon_file(&app);
    if out.exists() || app.is_empty() {
        return;
    }
    let bundle = bundle_path(h);
    if bundle.is_empty() {
        return;
    }
    std::thread::spawn(move || match bundle_icon_png(&bundle) {
        Some(png) => match image::load_from_memory(&png) {
            Ok(img) => {
                let img = img.resize(64, 64, image::imageops::FilterType::Lanczos3).to_rgba8();
                if write_png(&out, img.as_raw(), img.width()).is_ok() {
                    log(&format!("icon cached for {app}"));
                }
            }
            Err(_) => log(&format!("no icon for {app}")),
        },
        None => log(&format!("no icon for {app}")),
    });
}

fn bundle_icon_png(bundle: &str) -> Option<Vec<u8>> {
    unsafe {
        let pool = NSAutoreleasePool::new(nil);
        let ws: id = msg_send![class!(NSWorkspace), sharedWorkspace];
        let image: id = msg_send![ws, iconForFile: ns(bundle)];
        let mut out = None;
        if !image.is_null() {
            let size = cocoa::foundation::NSSize::new(64.0, 64.0);
            let _: () = msg_send![image, setSize: size];
            let tiff: id = msg_send![image, TIFFRepresentation];
            if !tiff.is_null() {
                let rep: id = msg_send![class!(NSBitmapImageRep), imageRepWithData: tiff];
                if !rep.is_null() {
                    let props: id = msg_send![class!(NSDictionary), dictionary];
                    let png: id = msg_send![rep, representationUsingType: 4u64 properties: props]; // NSBitmapImageFileTypePNG
                    if !png.is_null() {
                        let len: usize = msg_send![png, length];
                        let bytes: *const u8 = msg_send![png, bytes];
                        if !bytes.is_null() && len > 0 {
                            out = Some(std::slice::from_raw_parts(bytes, len).to_vec());
                        }
                    }
                }
            }
        }
        let _: () = msg_send![pool, drain];
        out
    }
}

/// Icons for apps already in History that are running now.
pub fn cache_open_app_icons(wanted: std::collections::HashSet<String>) {
    let missing: Vec<String> = wanted.into_iter().filter(|a| !icon_file(a).exists()).collect();
    if missing.is_empty() {
        return;
    }
    unsafe {
        let pool = NSAutoreleasePool::new(nil);
        let ws: id = msg_send![class!(NSWorkspace), sharedWorkspace];
        let apps: id = msg_send![ws, runningApplications];
        let n: usize = msg_send![apps, count];
        for i in 0..n {
            let a: id = msg_send![apps, objectAtIndex: i];
            let p: i32 = msg_send![a, processIdentifier];
            let h = p as usize as HWND;
            let name = icon_owner(h);
            if missing.contains(&name) {
                cache_app_icon(h, name);
            }
        }
        let _: () = msg_send![pool, drain];
    }
}
