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

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyBundleID: CFStringRef;
    static kTISPropertyInputSourceIsEnabled: CFStringRef;
    static kTISPropertyInputSourceIsSelected: CFStringRef;
    fn TISCreateInputSourceList(properties: Ref, all_installed: u8) -> Ref;
    fn TISGetInputSourceProperty(source: Ref, key: CFStringRef) -> Ref;
    fn TISRegisterInputSource(url: Ref) -> i32;
    fn TISEnableInputSource(source: Ref) -> i32;
    fn TISDisableInputSource(source: Ref) -> i32;
    fn TISSelectInputSource(source: Ref) -> i32;
    fn TISDeselectInputSource(source: Ref) -> i32;
}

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

/// macOS's entry for the input method, given to `f`; None when it knows of none.
fn with_source<T>(f: impl FnOnce(Ref) -> T) -> Option<T> {
    let bundle = CFString::new(&input_id()?);
    unsafe {
        let key = CFString::wrap_under_get_rule(kTISPropertyBundleID);
        let query = CFDictionary::from_CFType_pairs(&[(key, bundle)]);
        let list = TISCreateInputSourceList(query.as_concrete_TypeRef() as Ref, 1);
        if list.is_null() {
            return None;
        }
        let list: core_foundation::array::CFArray<CFType> = TCFType::wrap_under_create_rule(list as _);
        list.get(0).map(|s| f(s.as_CFTypeRef()))
    }
}

fn flag(source: Ref, key: CFStringRef) -> bool {
    unsafe {
        let v = TISGetInputSourceProperty(source, key);
        !v.is_null() && core_foundation::boolean::CFBoolean::wrap_under_get_rule(v as _).into()
    }
}

/// How far "Type for me" is set up.
pub fn typing_state() -> Typing {
    if shipped().is_none() || installed().is_none() {
        return Typing::Unavailable;
    }
    let found = with_source(|s| unsafe { (flag(s, kTISPropertyInputSourceIsEnabled), flag(s, kTISPropertyInputSourceIsSelected)) });
    match found {
        Some((true, true)) => Typing::On,
        Some((true, false)) => Typing::Ready,
        _ => Typing::Off,
    }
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
    let path = CFString::new(&to.to_string_lossy());
    let status = unsafe {
        let url: id = msg_send![class!(NSURL), fileURLWithPath: path.as_concrete_TypeRef() as id];
        TISRegisterInputSource(url as Ref)
    };
    if status != 0 {
        return Err(format!("macOS didn't take it ({status})"));
    }
    Ok(true)
}

/// The user turned "Type for me" on (`ask`: macOS may open Keyboard settings), or Voxa started
/// with it on (never asks).
pub fn typing_on(ask: bool) {
    if shipped().is_none() {
        return;
    }
    match install() {
        Ok(true) => log("input method: installed"),
        Ok(false) => {}
        Err(e) => return log(&format!("FAIL installing the input method: {e}")),
    }
    if ask && typing_state() == Typing::Off {
        let status = with_source(|s| unsafe { TISEnableInputSource(s) });
        log(&format!("input method: asked macOS to turn it on ({status:?})"));
    }
    select_typing();
}

/// Turned on in Keyboard settings but not running: start it. True once it runs. Asked about once a
/// second until then. After an update or a crash macOS leaves it stopped while its list still says
/// "selected", so Voxa opens it, and again every five seconds if it doesn't answer.
pub fn select_typing() -> bool {
    static TRIES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    match typing_state() {
        Typing::On if running() => {
            TRIES.store(0, std::sync::atomic::Ordering::Relaxed);
            return true;
        }
        Typing::On => {
            if TRIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 5 == 0 {
                if let Some(at) = installed() {
                    let done = std::process::Command::new("/usr/bin/open").arg("-g").arg(&at).status();
                    log(&format!("input method: opened ({:?})", done.map(|s| s.success())));
                }
            }
        }
        Typing::Ready => {
            let status = with_source(|s| unsafe { TISSelectInputSource(s) });
            log(&format!("input method: selected ({status:?})"));
        }
        Typing::Off | Typing::Unavailable => {}
    }
    false
}

/// Whether the input method answers.
fn running() -> bool {
    socket_path().is_some_and(|p| UnixStream::connect(p).is_ok())
}

/// "Type for me" was turned off: out of macOS's list and off the disk.
pub fn typing_off() {
    let Some(at) = installed().filter(|p| p.exists()) else { return };
    with_source(|s| unsafe {
        TISDeselectInputSource(s);
        TISDisableInputSource(s);
    });
    stop_running();
    match std::fs::remove_dir_all(&at) {
        Ok(()) => log("input method: removed"),
        Err(e) => log(&format!("FAIL removing the input method: {e}")),
    }
}

/// The page where macOS lists it.
pub fn open_keyboard_settings() {
    crate::os::open(std::ffi::OsStr::new("x-apple.systempreferences:com.apple.Keyboard-Settings.extension"));
}

/// What the process at the other end must be signed as: by whoever signed this one, with the bundle
/// id `peer`. The same rule as fromVoxa in the input method.
fn peer_requirement(mine: &str, own: &str, peer: &str) -> Option<String> {
    let (own, peer) = (format!("identifier \"{own}\""), format!("identifier \"{peer}\""));
    if mine.contains("cdhash") {
        // Ad hoc signed (a test build): there is no signer to compare, only the bundle id.
        Some(peer)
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
pub fn type_into(bundle: &str, text: &str) -> Result<(), NotTyped> {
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
        assert_eq!(peer_requirement("cdhash H\"aa\" or cdhash H\"bb\"", own, peer).unwrap(), format!("identifier \"{peer}\""));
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
