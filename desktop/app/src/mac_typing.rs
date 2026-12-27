//! macOS, "Type for me": Voxa's input method (desktop/macos/input-method) puts a dictation at the
//! cursor, without the permission pasting needs. This side installs it, turns it on when the user
//! asks, keeps it at Voxa's version, removes it, and hands it the text.
//!
//! It lives inside Voxa.app and is copied to ~/Library/Input Methods, the only place macOS looks.

use std::ffi::{CString, c_void};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use cocoa::base::id;
use core_foundation::base::{CFType, TCFType};
use core_foundation::data::CFData;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::{CFString, CFStringRef};
use objc::{class, msg_send, sel, sel_impl};

use crate::os::log;
use crate::rules::{NotTyped, Typing};

type Ref = *const c_void;

const SUFFIX: &str = ".inputmethod.Voxa";
const BUNDLE: &str = "Voxa Input.app";

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecGuestAttributeAudit: CFStringRef;
    fn SecCodeCopySelf(flags: u32, code: *mut Ref) -> i32;
    fn SecCodeCopyDesignatedRequirement(code: Ref, flags: u32, requirement: *mut Ref) -> i32;
    fn SecRequirementCopyString(requirement: Ref, flags: u32, text: *mut CFStringRef) -> i32;
    fn SecRequirementCreateWithString(text: CFStringRef, flags: u32, requirement: *mut Ref) -> i32;
    fn SecCodeCopyGuestWithAttributes(host: Ref, attributes: Ref, flags: u32, guest: *mut Ref) -> i32;
    fn SecCodeCheckValidity(code: Ref, flags: u32, requirement: Ref) -> i32;
}

unsafe extern "C" {
    fn getsockopt(fd: i32, level: i32, name: i32, value: *mut c_void, len: *mut u32) -> i32;
    fn confstr(name: i32, buf: *mut std::os::raw::c_char, len: usize) -> usize;
}

/// Voxa's own bundle id, or None outside an app bundle (cargo run, tests).
fn own_id() -> Option<String> {
    unsafe {
        let bundle: id = msg_send![class!(NSBundle), mainBundle];
        let s: id = msg_send![bundle, bundleIdentifier];
        if s.is_null() { None } else { Some(CFString::wrap_under_get_rule(s as CFStringRef).to_string()) }
    }
}

fn input_id() -> Option<String> {
    own_id().map(|i| i + SUFFIX)
}

/// The input method inside this Voxa.app.
fn shipped() -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?.parent()?.parent()?.join("Helpers").join(BUNDLE);
    p.is_dir().then_some(p)
}

/// Where macOS looks for it, named after the bundle id. None for a test copy (VOXA_DATA set) of the
/// real app: it would replace or remove the user's own. A test app has its own bundle id.
fn installed() -> Option<PathBuf> {
    let input = input_id()?;
    if std::env::var_os("VOXA_DATA").is_some() && input == format!("app.voxa.desktop{SUFFIX}") {
        return None;
    }
    let home = std::env::var_os("HOME")?;
    Some(Path::new(&home).join("Library/Input Methods").join(format!("{input}.app")))
}

/// Copy a folder by reading and writing its files, so the copy is Voxa's own and carries nothing
/// the browser attached to the download. macOS has checked Voxa itself by now: it is running.
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let dest = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &dest)?;
        } else {
            std::fs::write(&dest, std::fs::read(e.path())?)?;
            std::fs::set_permissions(&dest, e.metadata()?.permissions())?;
        }
    }
    Ok(())
}

/// Whether both folders hold the same files. False when one can't be read.
fn same_dir(a: &Path, b: &Path) -> bool {
    fn files(dir: &Path, at: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) -> std::io::Result<()> {
        for e in std::fs::read_dir(at)? {
            let p = e?.path();
            if p.is_dir() {
                files(dir, &p, out)?;
            } else {
                out.push((p.strip_prefix(dir).unwrap_or(&p).to_path_buf(), std::fs::read(&p)?));
            }
        }
        out.sort();
        Ok(())
    }
    let (mut x, mut y) = (Vec::new(), Vec::new());
    files(a, a, &mut x).is_ok() && files(b, b, &mut y).is_ok() && x == y
}

/// Have the shipped input method set itself up in macOS, or only say how far it is (see setUp in
/// main.m). Takes a few hundredths of a second: never on the thread that draws.
fn set_up(what: &str, path: Option<&Path>) -> Typing {
    let Some(exe) = shipped().filter(|_| installed().is_some()).map(|p| p.join("Contents/MacOS/VoxaInput")) else { return Typing::Unavailable };
    let out = std::process::Command::new(exe).arg(what).args(path).output();
    match out.as_ref().map(|o| o.stdout.trim_ascii()) {
        Ok(b"on") => Typing::On,
        Ok(b"ready") => Typing::Ready,
        _ => Typing::Off,
    }
}

/// How far "Type for me" is set up, as macOS says now (slow: see [`set_up`]).
pub fn typing_state() -> Typing {
    set_up("state", None)
}

/// Whether this Voxa has an input method to offer.
pub fn can_type() -> bool {
    shipped().is_some() && installed().is_some()
}

/// End the running input method; macOS starts the installed one again when it is next needed.
fn stop_running() {
    let Some(bundle) = input_id() else { return };
    unsafe {
        let name = CFString::new(&bundle);
        let apps: id = msg_send![class!(NSRunningApplication), runningApplicationsWithBundleIdentifier: name.as_concrete_TypeRef() as id];
        let n: usize = msg_send![apps, count];
        for i in 0..n {
            let app: id = msg_send![apps, objectAtIndex: i];
            let _: bool = msg_send![app, forceTerminate];
        }
    }
}

/// Copy the shipped input method into place if it isn't there or is another version.
/// Ok(true): it was copied.
fn install() -> Result<bool, String> {
    let (from, to) = (shipped().ok_or("not in this Voxa")?, installed().ok_or("no home folder")?);
    if same_dir(&from, &to) {
        return Ok(false);
    }
    let folder = to.parent().ok_or("no folder")?;
    // Whole or not at all: built beside the folder macOS watches, then moved into it.
    let fresh = folder.with_file_name(format!(".voxa-input-{}", std::process::id()));
    let done = (|| {
        std::fs::create_dir_all(folder)?;
        let _ = std::fs::remove_dir_all(&fresh);
        copy_dir(&from, &fresh)?;
        if to.exists() {
            std::fs::remove_dir_all(&to)?;
        }
        std::fs::rename(&fresh, &to)
    })();
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&fresh);
    }
    done.map_err(|e: std::io::Error| e.to_string())?;
    stop_running();
    set_up("register", Some(&to));
    Ok(true)
}

enum Job {
    On { ask: bool },
    Check,
    /// Tells the sender when it is done.
    Reconnect(Sender<()>),
    Off,
}

/// The input method was (re)started: apps that are already open don't know it yet.
static STARTED: AtomicBool = AtomicBool::new(false);
/// Apps a dictation already reconnected for since then: one that never connects costs the wait once.
static TRIED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Setting it up runs on a thread of its own, one thing at a time and in order.
fn worker() -> &'static Sender<Job> {
    static WORKER: OnceLock<Sender<Job>> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut tries = 0;
            for job in rx {
                match job {
                    Job::On { ask } => turn_on(ask),
                    Job::Check => check(&mut tries),
                    Job::Reconnect(done) => {
                        reconnect();
                        let _ = done.send(());
                    }
                    Job::Off => turn_off(),
                }
            }
        });
        tx
    })
}

/// The user turned "Type for me" on (`ask`: macOS may open Keyboard settings), or Voxa started
/// with it on (never asks).
pub fn typing_on(ask: bool) {
    let _ = worker().send(Job::On { ask });
}

/// "Type for me" was turned off: out of macOS's list and off the disk.
pub fn typing_off() {
    let _ = worker().send(Job::Off);
}

/// True once the input method runs. Until then, called once a second, it gets it going.
pub fn typing_runs() -> bool {
    let runs = running();
    if !runs {
        let _ = worker().send(Job::Check);
    } else if STARTED.swap(false, Ordering::Relaxed) {
        TRIED.lock().unwrap().clear();
        let _ = worker().send(Job::Reconnect(std::sync::mpsc::channel().0));
    }
    runs
}

fn turn_on(ask: bool) {
    if !can_type() {
        return;
    }
    match install() {
        Ok(true) => {
            STARTED.store(true, Ordering::Relaxed);
            log("input method: installed")
        }
        Ok(false) => {}
        Err(e) => return log(&format!("FAIL installing the input method: {e}")),
    }
    if ask {
        let open = settings_running();
        log(&format!("input method: asked macOS to turn it on (was {:?})", set_up("enable", None)));
        if open {
            // macOS drops its question when System Settings is already open: close it and ask again,
            // unless the user allowed Voxa before and there is no question.
            std::thread::sleep(Duration::from_millis(500));
            if typing_state() == Typing::Off {
                close_settings();
                set_up("enable", None);
                log("input method: asked again with System Settings closed first");
            }
        }
    }
}

/// System Settings, as macOS's running applications.
fn each_settings(mut f: impl FnMut(id)) {
    unsafe {
        let name = CFString::new("com.apple.systempreferences");
        let apps: id = msg_send![class!(NSRunningApplication), runningApplicationsWithBundleIdentifier: name.as_concrete_TypeRef() as id];
        let n: usize = msg_send![apps, count];
        for i in 0..n {
            f(msg_send![apps, objectAtIndex: i]);
        }
    }
}

fn settings_running() -> bool {
    let mut any = false;
    each_settings(|_| any = true);
    any
}

/// Quit System Settings the way Cmd+Q does, and wait until it is gone.
fn close_settings() {
    each_settings(|app| unsafe {
        let _: bool = msg_send![app, terminate];
    });
    for _ in 0..30 {
        if !settings_running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(300));
}

/// Turned on in Keyboard settings but not running: start it. After an update or a crash macOS
/// leaves it stopped while its list still says "selected", so Voxa opens it, and again every five
/// checks if it doesn't answer.
fn check(tries: &mut u32) {
    if running() {
        *tries = 0;
        return;
    }
    match typing_state() {
        Typing::On => {
            if *tries % 5 == 0 {
                if let Some(at) = installed() {
                    STARTED.store(true, Ordering::Relaxed);
                    let done = std::process::Command::new("/usr/bin/open").arg("-g").arg(&at).status();
                    log(&format!("input method: opened ({:?})", done.map(|s| s.success())));
                }
            }
            *tries += 1;
        }
        Typing::Ready => {
            STARTED.store(true, Ordering::Relaxed);
            log(&format!("input method: selected (now {:?})", set_up("select", None)));
        }
        Typing::Off | Typing::Unavailable => {}
    }
}

/// Make the apps that are already open connect to the running input method. An app looks for it
/// only when macOS's list changes, so it is taken off the list and put back: macOS remembers that
/// the user allowed it and doesn't ask again. Without this every open app had to be reopened after
/// "Type for me" was turned on, and after each update.
fn reconnect() {
    // Never when macOS would ask the user again: that question may only follow a click.
    if typing_state() != Typing::On || set_up("allowed", None) != Typing::On {
        return;
    }
    set_up("remove", None);
    std::thread::sleep(Duration::from_millis(300));
    set_up("enable", None);
    let mut now = Typing::Off;
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(200));
        now = set_up("select", None);
        if now == Typing::On {
            break;
        }
    }
    log(&format!("input method: open apps reconnected (now {now:?})"));
}

/// Hand the text to the app in front. One that hasn't connected yet is reconnected in the
/// background, once, and this dictation is copied: the next one is typed. This runs on the UI
/// thread, inside the paste, so it never waits for the reconnect (waiting froze the strip, Esc and
/// the shortcut for 3 to 15 s). Only an app still not connected after that is told to reopen.
pub fn type_or_reconnect(app: &str, text: &str) -> Result<(), NotTyped> {
    let first = type_into(app, text);
    if first != Err(NotTyped::AppNotConnected) {
        return first;
    }
    {
        let mut tried = TRIED.lock().unwrap();
        if tried.iter().any(|t| t == app) {
            return first;
        }
        tried.push(app.to_string());
    }
    let _ = worker().send(Job::Reconnect(std::sync::mpsc::channel().0));
    Err(NotTyped::Reconnecting)
}

fn turn_off() {
    let Some(at) = installed().filter(|p| p.exists()) else { return };
    set_up("remove", None);
    stop_running();
    match std::fs::remove_dir_all(&at) {
        Ok(()) => log("input method: removed"),
        Err(e) => log(&format!("FAIL removing the input method: {e}")),
    }
}

/// Whether the input method answers.
fn running() -> bool {
    socket_path().is_some_and(|p| UnixStream::connect(p).is_ok())
}

/// What the process at the other end must be signed as: by whoever signed this one, with the bundle
/// id `peer`. The same rule as fromVoxa in the input method. An ad hoc signed Voxa (a test build)
/// trusts nobody: anyone can ad hoc sign a program with Voxa's bundle id, so a bundle id alone would
/// let any local program receive dictations, or make the input method type into any app.
fn peer_requirement(mine: &str, own: &str, peer: &str) -> Option<String> {
    let (own, peer) = (format!("identifier \"{own}\""), format!("identifier \"{peer}\""));
    if mine.contains("cdhash") {
        None
    } else {
        mine.contains(&own).then(|| mine.replace(&own, &peer))
    }
}

/// Whether the process that answers on `s` is Voxa's input method: a dictation is private.
fn is_input_method(s: &UnixStream) -> bool {
    const SOL_LOCAL: i32 = 0;
    const LOCAL_PEERTOKEN: i32 = 6;
    let (Some(own), Some(peer)) = (own_id(), input_id()) else { return false };
    let mut token = [0u32; 8];
    let mut len = std::mem::size_of_val(&token) as u32;
    // A Core Foundation object from a call that returns one, released when dropped.
    fn made(f: impl FnOnce(*mut Ref) -> i32) -> Option<CFType> {
        let mut out: Ref = std::ptr::null();
        let status = f(&mut out);
        (status == 0 && !out.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(out) })
    }
    unsafe {
        if getsockopt(s.as_raw_fd(), SOL_LOCAL, LOCAL_PEERTOKEN, token.as_mut_ptr() as *mut c_void, &mut len) != 0 {
            return false;
        }
        let bytes: Vec<u8> = token.iter().flat_map(|w| w.to_ne_bytes()).collect();
        let who = CFDictionary::from_CFType_pairs(&[(CFString::wrap_under_get_rule(kSecGuestAttributeAudit), CFData::from_buffer(&bytes))]);
        (|| {
            let me = made(|o| SecCodeCopySelf(0, o))?;
            let mine = made(|o| SecCodeCopyDesignatedRequirement(me.as_CFTypeRef(), 0, o))?;
            let text = made(|o| SecRequirementCopyString(mine.as_CFTypeRef(), 0, o as *mut CFStringRef))?;
            let rule = CFString::new(&peer_requirement(&text.downcast::<CFString>()?.to_string(), &own, &peer)?);
            let wanted = made(|o| SecRequirementCreateWithString(rule.as_concrete_TypeRef(), 0, o))?;
            let code = made(|o| SecCodeCopyGuestWithAttributes(std::ptr::null(), who.as_concrete_TypeRef() as Ref, 0, o))?;
            Some(SecCodeCheckValidity(code.as_CFTypeRef(), 0, wanted.as_CFTypeRef()) == 0)
        })()
        .unwrap_or(false)
    }
}

fn socket_path() -> Option<PathBuf> {
    const CS_DARWIN_USER_CACHE_DIR: i32 = 65538;
    let mut buf = vec![0u8; 1024];
    let n = unsafe { confstr(CS_DARWIN_USER_CACHE_DIR, buf.as_mut_ptr() as *mut _, buf.len()) };
    if n == 0 || n > buf.len() {
        return None;
    }
    buf.truncate(n - 1);
    Some(Path::new(std::ffi::OsStr::from_bytes(CString::new(buf).ok()?.as_bytes())).join(format!("{}.type", own_id()?)))
}

/// Type `text` at the cursor of the app `bundle`, which is in front.
fn type_into(bundle: &str, text: &str) -> Result<(), NotTyped> {
    let Some(mut s) = socket_path().and_then(|p| UnixStream::connect(p).ok()) else { return Err(NotTyped::Off) };
    let limit = Some(Duration::from_secs(2));
    if s.set_read_timeout(limit).is_err() || s.set_write_timeout(limit).is_err() || !is_input_method(&s) {
        log("FAIL what answers for the input method isn't Voxa's: nothing sent");
        return Err(NotTyped::Failed);
    }
    let mut reply = String::new();
    let sent = s
        .write_all(format!("{bundle}\n{text}").as_bytes())
        .and_then(|_| s.shutdown(std::net::Shutdown::Write))
        .and_then(|_| s.take(64).read_to_string(&mut reply));
    if let Err(e) = sent {
        log(&format!("  the input method didn't answer: {e}"));
    }
    NotTyped::from_reply(&reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only Voxa and its own input method talk to each other: same signer, the other's bundle id.
    #[test]
    fn the_peer_must_have_the_same_signer() {
        let (own, peer) = ("app.voxa.desktop", "app.voxa.desktop.inputmethod.Voxa");
        let signed = "identifier \"app.voxa.desktop\" and certificate leaf = H\"234169958ff154d6df322bce8b16df1a85e9c40c\"";
        assert_eq!(
            peer_requirement(signed, own, peer).unwrap(),
            "identifier \"app.voxa.desktop.inputmethod.Voxa\" and certificate leaf = H\"234169958ff154d6df322bce8b16df1a85e9c40c\""
        );
        assert_eq!(peer_requirement("cdhash H\"aa\" or cdhash H\"bb\"", own, peer), None, "an ad hoc build trusts nobody: a bundle id alone can be faked");
        assert_eq!(peer_requirement("anchor apple", own, peer), None, "an unknown rule trusts nobody");
        // Both sides swap the same way.
        let c = include_str!("../../macos/input-method/main.m");
        assert!(c.contains("stringByReplacingOccurrencesOfString:own withString:theirs") && c.contains("else rule = nil;"));
        assert!(c.contains(&format!("@\"{SUFFIX}\"")));
    }

    #[test]
    fn an_updated_input_method_is_noticed() {
        let root = std::env::temp_dir().join(format!("voxa-typing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(a.join("Contents/MacOS")).unwrap();
        std::fs::write(a.join("Contents/MacOS/x"), "1").unwrap();
        assert!(!same_dir(&a, &b), "not installed");
        copy_dir(&a, &b).unwrap();
        assert!(same_dir(&a, &b));
        std::fs::write(a.join("Contents/MacOS/x"), "2").unwrap();
        assert!(!same_dir(&a, &b), "another version");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// macOS gives a process one snapshot of its keyboards: asked in Voxa itself, turning "Type for
    /// me" off and on again never came back on.
    #[test]
    fn macos_is_always_asked_from_a_new_process() {
        let me = include_str!("mac_typing.rs");
        assert!(!me[..me.find("mod tests").unwrap()].contains("TIS"));
    }

    /// Apps that were already open never connected after "Type for me" was turned on, so every one of
    /// them had to be reopened: they are reconnected whenever the input method starts, and once more
    /// when a dictation finds one that isn't.
    #[test]
    fn open_apps_are_reconnected_when_it_starts() {
        let me = include_str!("mac_typing.rs").replace("\r\n", "\n");
        let body = |name: &str| {
            let at = &me[me.find(&format!("\n{name}(")).unwrap() + 1..];
            at[..at.find("\n}\n").unwrap()].to_string()
        };
        for f in ["fn turn_on", "fn check"] {
            assert!(body(f).contains("STARTED.store(true"), "{f} starts it without saying so");
        }
        assert!(body("pub fn typing_runs").contains("Job::Reconnect"));
        assert!(body("pub fn type_or_reconnect").contains("Job::Reconnect"));
        // Only what the user has turned on is turned on again.
        let r = body("fn reconnect");
        assert!(r.find("if typing_state() != Typing::On || set_up(\"allowed\"").unwrap() < r.find("\"remove\"").unwrap());
        // macOS drops its question while System Settings is open.
        let on = body("fn turn_on");
        assert!(on.contains("if ask {") && on.contains("close_settings()"));
    }

    /// Review of PR 10. The paste runs on the UI thread, so typing never waits there; an ad hoc build
    /// trusts no peer, on either side; a second input method never takes the live one's socket; and
    /// "no text field" is never reported as "reopen this app" for an app opened after it started.
    #[test]
    fn typing_never_blocks_and_trusts_only_a_signed_voxa() {
        let me = include_str!("mac_typing.rs").replace("\r\n", "\n");
        let t = &me[me.find("\npub fn type_or_reconnect(").unwrap()..];
        let t = &t[..t.find("\n}\n").unwrap()];
        assert!(!t.contains("recv_timeout") && !t.contains("sleep("), "type_or_reconnect waits on the UI thread");
        assert!(t.contains("Err(NotTyped::Reconnecting)"));
        let m = include_str!("../../macos/input-method/main.m").replace("\r\n", "\n");
        assert!(m.contains("if ([rule containsString:@\"cdhash\"]) rule = nil;"), "the input method trusts an ad hoc peer");
        let main = &m[m.find("int main(").unwrap()..];
        assert!(main.find("if (!server)").unwrap() < main.find("listenAt(host)").unwrap(), "the socket is taken before the server is known to run");
        let listen = &m[m.find("static int listenAt(").unwrap()..];
        let listen = &listen[..listen.find("\n}\n").unwrap()];
        assert!(listen.find("connect(").unwrap() < listen.find("unlink(").unwrap(), "a live socket is unlinked");
        let answer = &m[m.find("static NSString *answer(").unwrap()..];
        assert!(answer.contains("if (!field) return [connected containsObject:app] || !openedBefore(app) ? @\"nofield\" : @\"new\";"));
    }

    /// The dictation is never logged, by either side.
    #[test]
    fn the_input_method_logs_no_text_and_reads_no_keys() {
        let c = include_str!("../../macos/input-method/main.m");
        assert_eq!(c.matches("NSLog(").count(), 1);
        assert!(c.contains("signal(SIGPIPE, SIG_IGN);"), "a caller that hangs up ended it");
        assert!(!c.contains("handleEvent") && !c.contains("inputText:"));
        assert!(c.contains("return 0;\n}\n@end"));
    }
}
