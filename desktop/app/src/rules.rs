//! Small decisions of the desktop shell, kept apart from GPUI and the OS so each one is tested.

use voxa_core::copy::StripText;
use voxa_core::{Effect, Flow, JobId, JobState, Mic, Problem, State, TranscribeError};

use crate::audio::{MicError, Trouble};
use crate::store::{Status, NOT_REACHED, NO_REPLY, NO_SPEECH, RECORDING, WAITING_NETWORK, WAITING_SIGN_IN, WRITING};

/// The room's own loudness, learned from the mic, so the ink line moves for a voice and not for the
/// room. A Mac's built-in mic hears a quiet room at about -37 dB, where the meter's fixed scale
/// (made on a Windows PC) already draws speech: the line went up and down in silence.
/// Fed one meter level (0..1) per 40 ms tick.
pub struct Room {
    floor: f32,
    heard: std::collections::VecDeque<f32>,
    ticks: u32,
}

impl Default for Room {
    fn default() -> Self {
        Self { floor: 0.5, heard: Default::default(), ticks: 0 }
    }
}

impl Room {
    /// The mic's first 0.3 s, while it fades in, says nothing about the room.
    const WARM_UP: u32 = 8;
    /// 6 s: long enough to hold a gap between words.
    const WINDOW: usize = 150;
    /// 1 s of sound before the floor moves.
    const ENOUGH: usize = 25;
    /// Loud speech without a gap is never taken for the room.
    const HIGHEST: f32 = 0.75;
    /// About 3 dB: how much a quiet room wavers.
    const MARGIN: f32 = 0.12;

    /// A new take: the room is remembered, the sound of the last take isn't.
    pub fn new_take(&mut self) {
        self.heard.clear();
        self.ticks = 0;
    }

    /// The meter level with the room taken out. `learns` false (Windows): the level as it is.
    pub fn voice(&mut self, level: f32, learns: bool) -> f32 {
        if !learns {
            return level;
        }
        self.ticks += 1;
        if self.ticks > Self::WARM_UP {
            self.heard.push_back(level);
            if self.heard.len() > Self::WINDOW {
                self.heard.pop_front();
            }
        }
        if self.heard.len() >= Self::ENOUGH {
            let mut sorted: Vec<f32> = self.heard.iter().copied().collect();
            sorted.sort_by(f32::total_cmp);
            let quiet = sorted[sorted.len() / 10].min(Self::HIGHEST);
            self.floor += (quiet - self.floor) * 0.1;
        }
        let from = self.floor + Self::MARGIN;
        ((level - from) / (1.0 - from)).clamp(0.0, 1.0)
    }
}

/// What to do with a take the core asks to upload.
#[derive(Debug, PartialEq)]
pub enum Plan {
    /// The mic gave nothing, or the file couldn't be written: a job-scoped answer.
    Trouble(Mic),
    /// Quiet all through: never sent, answered as no speech.
    Silence,
    Upload,
}

pub fn transcribe_plan(trouble: Option<Trouble>, peak: Option<f32>, silence: f32) -> Plan {
    let quiet = peak.is_none_or(|p| p < silence);
    match trouble {
        Some(Trouble::Disk) if quiet => Plan::Trouble(Mic::CantSave),
        Some(Trouble::MicStopped) if quiet => Plan::Trouble(Mic::Stopped),
        _ if peak.is_some_and(|p| p < silence) => Plan::Silence,
        _ => Plan::Upload,
    }
}

/// Hunt 2: a dictation that finished off the strip only gets a toast when the answer changed it
/// (a late answer the core ignored, for a cancelled retry, changes nothing and says nothing).
pub fn answer_changed_job(effects: &[Effect], job: JobId) -> bool {
    effects.contains(&Effect::SaveJob { job })
}

/// The History row for a job's state: (text, status), or None to remove the entry.
/// `text_now` is the entry's text in History, kept while it is written out again. `held`: its
/// upload waits after a failed try (so it isn't "being written out" yet).
pub fn history_row(state: &JobState, text_now: &str, held: bool) -> Option<(String, Status)> {
    let waiting = |w: &str| Some((String::new(), Status::Waiting(w.into())));
    match state {
        JobState::Recording => waiting(RECORDING),
        JobState::Transcribing if held => Some((text_now.to_string(), Status::Waiting(WAITING_NETWORK.into()))),
        JobState::Transcribing => Some((text_now.to_string(), Status::Waiting(WRITING.into()))),
        JobState::WaitingForNetwork => waiting(WAITING_NETWORK),
        JobState::Ready(t) | JobState::Delivered(t) if t.trim().is_empty() => None,
        JobState::Ready(t) => Some((t.clone(), Status::Ready)),
        JobState::Delivered(t) => Some((t.clone(), Status::Pasted)),
        JobState::Failed(e) if e.needs_sign_in() => waiting(WAITING_SIGN_IN),
        JobState::Failed(TranscribeError::Server(204)) => Some((String::new(), Status::Failed(NO_SPEECH.into()))),
        JobState::Failed(e) => Some((String::new(), Status::Failed(failed_word(e, cfg!(target_os = "macos")).into()))),
        JobState::Discarded => None,
    }
}

/// History's "Send now" or "Write it out again" for a dictation of this run.
#[derive(Debug, PartialEq)]
pub enum Route {
    /// Still recording, being written out or on the strip: its result is on the way.
    Busy,
    /// Waiting or failed: the core sends it (on the strip when free, else in the background).
    Retry,
    /// Already written out: write it out again in the background, never pasted.
    Rewrite,
}

pub fn resend_route(flow: &Flow, job: JobId) -> Route {
    if flow.in_progress(job) {
        return Route::Busy;
    }
    match flow.job(job).map(|j| &j.state) {
        Some(JobState::Ready(_) | JobState::Delivered(_)) => Route::Rewrite,
        Some(JobState::WaitingForNetwork | JobState::Failed(_)) => Route::Retry,
        _ => Route::Busy,
    }
}

/// Why the mic wouldn't open, beyond what the core's readiness can say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MicNote {
    InUse,
}

/// Realworld 18: the readiness for a mic that wouldn't open. Only a refused access is "denied"
/// (which offers the privacy settings).
pub fn mic_failure(e: &MicError) -> (Mic, Option<MicNote>) {
    match e {
        MicError::NoDevice => (Mic::Missing, None),
        MicError::Disk(_) => (Mic::CantSave, None),
        MicError::Blocked(_) => (Mic::Denied, None),
        MicError::InUse(_) => (Mic::Stopped, Some(MicNote::InUse)),
        MicError::Failed(_) => (Mic::Stopped, None),
    }
}

/// Hunt 10: tried again at once only when the connection never got through, and only for the
/// take on the strip. A timeout may mean ChatGPT got the audio and is still writing it out:
/// trying again would transcribe the same take twice. That waits for the user's Retry.
pub fn quick_retry(result: &Result<String, TranscribeError>, strip: bool) -> bool {
    strip && matches!(result, Err(TranscribeError::Offline))
}

/// ChatGPT answered, but its reply had no text in it.
pub const BLANK_REPLY: TranscribeError = TranscribeError::Server(200);

/// macOS: a blank transcript for a recording with speech in it is ChatGPT's error, not silence. As
/// a failed upload the recording is kept and can be sent again, as often as it takes.
pub fn blank_is_an_error(result: Result<String, TranscribeError>, mac: bool, has_speech: impl FnOnce() -> bool) -> Result<String, TranscribeError> {
    match result {
        Ok(t) if mac && t.trim().is_empty() && has_speech() => Err(BLANK_REPLY),
        other => other,
    }
}

/// History's word for a failed upload.
pub fn failed_word(e: &TranscribeError, mac: bool) -> &'static str {
    if mac && *e == BLANK_REPLY { NO_REPLY } else { NOT_REACHED }
}

/// macOS: the strip after a blank reply.
pub fn blank_reply_text(flow: &Flow, mac: bool) -> Option<StripText> {
    let State::NeedsYou(Problem::Unreachable { job }) = flow.state() else { return None };
    let blank = matches!(flow.job(*job).map(|j| &j.state), Some(JobState::Failed(e)) if *e == BLANK_REPLY);
    (mac && blank).then(|| StripText {
        title: "Response error. Please try again".into(),
        detail: Some("Your recording is kept in History".into()),
        action: Some("Try again".into()),
        dismissable: true,
    })
}

/// macOS: the strip says that Esc cancels, only while it does (Esc is let go while paused, and
/// another app may hold it).
pub fn esc_hint(mac: bool, esc_bound: bool) -> Option<&'static str> {
    (mac && esc_bound).then_some("Esc to cancel")
}

/// The strip's words when the desktop knows more than the core: the paste was refused by an
/// admin window, or another app holds the microphone.
pub fn strip_override(state: &State, paste_refused: Option<JobId>, no_access: Option<PasteAccess>, mic_note: Option<MicNote>) -> Option<StripText> {
    match state {
        State::NeedsYou(Problem::PasteFailed { job }) if no_access.is_some_and(|a| a.job == *job) => Some(if no_access.is_some_and(|a| a.allowed) {
            StripText {
                title: "Voxa can paste now".into(),
                detail: Some("Click where the text goes, then paste".into()),
                action: Some("Paste".into()),
                dismissable: true,
            }
        } else {
            StripText {
                title: "macOS doesn't let Voxa paste here yet".into(),
                detail: Some("It's copied, press Cmd+V. Allow Voxa to paste next time".into()),
                action: Some("Open settings".into()),
                dismissable: true,
            }
        }),
        State::NeedsYou(Problem::PasteFailed { job }) if paste_refused == Some(*job) => Some(StripText {
            title: "Couldn't paste into this window".into(),
            detail: Some("It's copied, press Ctrl+V".into()),
            action: None,
            dismissable: true,
        }),
        State::Blocked(voxa_core::Blocker::MicStopped) if mic_note == Some(MicNote::InUse) => Some(StripText {
            title: "Another app is using the microphone".into(),
            detail: Some("Close it, then press your shortcut again".into()),
            action: None,
            dismissable: true,
        }),
        _ => None,
    }
}

/// A dictation macOS didn't let Voxa paste, and whether the user has allowed it since.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PasteAccess {
    pub job: JobId,
    pub allowed: bool,
}

/// A dictation that was copied for the user to paste, and the app macOS doesn't allow Voxa to
/// paste into (None: "Paste for me" is off).
#[derive(Clone, Debug, PartialEq)]
pub struct Copied {
    pub job: JobId,
    pub not_allowed_in: Option<String>,
    /// "Type for me" is on, but this app was open before it was.
    pub reopen: Option<String>,
}

/// macOS, "Type for me": how far Voxa's input method is set up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Typing {
    /// This Voxa has no input method (Windows, a build without it).
    Unavailable,
    /// Not turned on in macOS.
    Off,
    /// Turned on in Keyboard settings, not running yet.
    Ready,
    On,
}

/// Why a dictation wasn't typed: it is pasted or copied instead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NotTyped {
    /// The input method isn't running.
    Off,
    /// No text field has the cursor, or it is in another app.
    NoField,
    /// The app in front was open before the input method and hasn't noticed it.
    AppNotConnected,
    Failed,
}

impl NotTyped {
    /// The input method's one-word answer.
    pub fn from_reply(reply: &str) -> Result<(), Self> {
        match reply {
            "typed" => Ok(()),
            "nofield" | "elsewhere" => Err(Self::NoField),
            "new" => Err(Self::AppNotConnected),
            _ => Err(Self::Failed),
        }
    }
}

/// macOS, Settings: what Voxa does with the words when a dictation ends. One choice, not two
/// switches: with "Paste for me" off and "Type for me" on, the words still appeared by themselves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Finish {
    Copy,
    Type,
    Paste,
}

impl Finish {
    pub fn now(types: bool, pastes: bool) -> Self {
        match (types, pastes) {
            (true, _) => Self::Type,
            (false, true) => Self::Paste,
            (false, false) => Self::Copy,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Copy => "Copy only",
            Self::Type => "Type for me",
            Self::Paste => "Paste for me",
        }
    }

    /// Exactly one way is on.
    pub fn choose(self, s: &mut crate::store::Settings) {
        s.type_for_me = self == Self::Type;
        s.paste_for_me = Some(self == Self::Paste);
    }
}

/// Settings, under that choice: what it does, and what macOS will ask. `allowed`: macOS lets Voxa
/// paste; `page`: where it is allowed.
pub fn finish_text(finish: Finish, typing: Typing, allowed: bool, page: &str) -> String {
    let per_app = page == "System & App Protection Override";
    match finish {
        Finish::Copy => "Your words are copied, and you press Cmd+V. Nothing is put in for you.".into(),
        Finish::Type if typing == Typing::On => "Voxa puts all your words where your cursor is, with no permission to give. If an app that was already open doesn't get them, quit it and open it again once.".into(),
        Finish::Type => "One step left: turn on Voxa in Keyboard settings, under input sources. Until then your words are copied.".into(),
        Finish::Paste if allowed && per_app => format!("Voxa presses Cmd+V for you in the apps you allow in {page}. Elsewhere your words are copied."),
        Finish::Paste if allowed => "Voxa presses Cmd+V for you.".into(),
        Finish::Paste => format!("macOS has to allow it, in {page}: add Voxa with the plus button. macOS warns that an app allowed there could control your Mac. Voxa uses it only to press Cmd+V.{}", if per_app { " You can allow only the apps you dictate into." } else { "" }),
    }
}

/// The strip after a dictation Voxa typed.
pub fn typed_text(flow: &Flow, typed: Option<JobId>) -> Option<StripText> {
    let State::Delivered { job } = flow.state() else { return None };
    let app = &flow.job(*job).filter(|_| typed == Some(*job))?.target.app;
    Some(StripText { title: format!("Typed in {app}"), detail: None, action: None, dismissable: false })
}

/// macOS: whether Voxa pastes by itself. Off until the user turns it on; someone who gave the
/// permission before the setting existed keeps it on. Windows always pastes.
pub fn pastes_for_user(mac: bool, chosen: Option<bool>, allowed: impl FnOnce() -> bool) -> bool {
    !mac || chosen.unwrap_or_else(allowed)
}

/// macOS's name for the page that lets Voxa paste. `per_app`: this macOS (27.3 on) allows it app
/// by app; `major`: the macOS version, if known.
pub fn access_page(per_app: bool, major: Option<u32>) -> &'static str {
    match (per_app, major) {
        (true, _) => "System & App Protection Override",
        (false, Some(27..)) => "Device Control and Data Access",
        _ => "Accessibility",
    }
}

/// The strip's words in copy mode: a finished dictation, and one waiting for a sign-in.
pub fn copied_text(state: &State, copied: Option<&Copied>, pastes: bool) -> Option<StripText> {
    match state {
        State::Delivered { job } => copied.filter(|c| c.job == *job).map(|c| StripText {
            title: "Copied, press Cmd+V".into(),
            detail: match (&c.reopen, &c.not_allowed_in) {
                (Some(app), _) => Some(format!("To let Voxa type in {app}, quit it and open it again")),
                (None, app) => app.as_ref().map(|app| format!("Voxa isn't allowed to paste in {app}")),
            },
            action: None,
            dismissable: false,
        }),
        State::NeedsYou(Problem::SignInToSend { .. }) if !pastes => Some(StripText {
            title: "Sign in to send this".into(),
            detail: Some("Your recording is kept. The words are copied after".into()),
            action: Some("Sign in".into()),
            dismissable: true,
        }),
        _ => None,
    }
}

/// What a paste did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PasteResult {
    Pasted,
    /// An admin window would drop the keys: the text was left on the clipboard instead.
    #[cfg_attr(not(windows), allow(dead_code))] // only Windows refuses (UIPI)
    Refused,
    /// macOS doesn't allow Voxa to paste into this app: nothing was sent, the text was left on
    /// the clipboard.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    NoAccess,
    Failed,
}

/// Integrity of a process's token, as far as Voxa can tell.
#[cfg_attr(not(windows), allow(dead_code))] // Windows only (UIPI); its tests run everywhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Integrity {
    Level(u32),
    /// The process exists but its token can't be read: elevated or protected.
    Hidden,
    Unknown,
}

/// Windows' high integrity level (an elevated "Run as administrator" process).
#[cfg_attr(not(windows), allow(dead_code))] // Windows only (UIPI); its tests run everywhere.
pub const HIGH: u32 = 0x3000;

/// Realworld 13: Windows silently drops keys sent to a window of a higher integrity level
/// (UIPI). Then Voxa must not claim it pasted.
#[cfg_attr(not(windows), allow(dead_code))] // Windows only (UIPI); its tests run everywhere.
pub fn paste_refused(own: u32, target: Integrity) -> bool {
    match target {
        Integrity::Level(t) => t > own,
        Integrity::Hidden => own < HIGH,
        Integrity::Unknown => false,
    }
}

/// Hunt 21: the session a check read from disk, adopted only if no upload adopted a newer
/// refreshed one while the check ran.
pub struct SessionSlot<S> {
    pub session: Option<S>,
    /// Goes up each time an upload's refreshed session is adopted.
    adopted: u64,
}

impl<S> Default for SessionSlot<S> {
    fn default() -> Self {
        Self { session: None, adopted: 0 }
    }
}

impl<S> SessionSlot<S> {
    pub fn version(&self) -> u64 {
        self.adopted
    }
    pub fn adopt_refreshed(&mut self, s: S) {
        self.session = Some(s);
        self.adopted += 1;
    }
    /// A check that started at `version` finished with `checked`.
    pub fn adopt_checked(&mut self, version: u64, checked: Option<S>) {
        if self.adopted == version || self.session.is_none() {
            self.session = checked;
        }
    }
    /// A sign-in or sign-out: whatever was adopted before no longer counts.
    pub fn reset(&mut self, s: Option<S>) {
        self.session = s;
        self.adopted += 1;
    }
}

/// Hunt 22: one strip rebuild at a time, so a window is never left behind.
#[derive(Default)]
pub struct Rebuild {
    running: bool,
}

impl Rebuild {
    /// Whether a rebuild may start now (none is in flight).
    pub fn begin(&mut self) -> bool {
        !std::mem::replace(&mut self.running, true)
    }
    pub fn end(&mut self) {
        self.running = false;
    }
}

/// Hunt 20: what "Send now" does when there is no session in memory.
#[derive(Debug, PartialEq)]
pub enum NoSession {
    /// The first check hasn't answered yet: wait for it, never open the sign-in window.
    WaitForCheck,
    /// Signed out for sure: open the sign-in window (once).
    SignIn,
}

pub fn without_session(known: voxa_core::Session) -> NoSession {
    match known {
        voxa_core::Session::Unknown => NoSession::WaitForCheck,
        _ => NoSession::SignIn,
    }
}

/// The stalled-mic watchdog: a take whose mic delivers nothing 0.7 s after it went live (start or
/// resume) gets its stream restarted once (a Bluetooth reconnect, sleep or an audio service
/// restart left it dead and the take was lost as "silence"). Never while paused.
pub fn revive_mic(mic_on: bool, paused: bool, revived: bool, live_for: std::time::Duration, stalled: bool) -> bool {
    mic_on && !paused && !revived && live_for > std::time::Duration::from_millis(700) && stalled
}

/// The shortcut is paused while the user picks a new one in Settings; if the window closed
/// meanwhile (nobody answers), it comes back by itself after 30 s instead of staying dead.
pub fn shortcut_pick_timed_out(paused: bool, paused_for: Option<std::time::Duration>) -> bool {
    paused && paused_for.is_some_and(|d| d > std::time::Duration::from_secs(30))
}

/// Esc is Voxa's only while a take is recording (not paused): never taken from other apps otherwise.
pub fn esc_wanted(state: &State) -> bool {
    matches!(state, State::Recording { paused: false, .. })
}

/// History is written from a job only when the job's state changed since the last write: a
/// rewrite on every tick undid the user's edits and brought deleted dictations back.
pub fn sync_needed(last_synced: Option<&JobState>, now: &JobState) -> bool {
    last_synced != Some(now)
}

/// Start with Windows (macOS: open at login) is the real user's setting: a test copy never changes it.
pub fn changes_login_item(test_copy: bool) -> bool {
    !test_copy
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Edits and deletes came back: an unchanged job is never written to History again.
    #[test]
    fn an_unchanged_job_is_not_written_to_history_again() {
        let pasted = JobState::Delivered("hello".into());
        assert!(sync_needed(None, &pasted), "first time");
        assert!(!sync_needed(Some(&pasted), &pasted), "same state: the user's edit or delete stays");
        assert!(sync_needed(Some(&JobState::Transcribing), &pasted));
    }

    /// Finishing the tour in a test copy switched the real Start with Windows on.
    #[test]
    fn a_test_copy_never_changes_the_real_login_item() {
        assert!(!changes_login_item(true));
        assert!(changes_login_item(false));
        let remote = include_str!("remote.rs");
        let f = remote.find("pub fn set_autostart").expect("set_autostart");
        let guard = remote[f..].find("changes_login_item").expect("set_autostart checks for a test copy");
        let write = remote[f..].find("os::set_start_with_windows").expect("writes the login item");
        assert!(guard < write, "the test copy check comes before the write");
    }

    /// Mic dead after a reconnect or sleep: restarted once, never while paused or right at the start.
    #[test]
    fn a_mic_that_delivers_nothing_is_restarted_once_and_never_while_paused() {
        use std::time::Duration as D;
        assert!(revive_mic(true, false, false, D::from_millis(800), true));
        assert!(!revive_mic(true, false, true, D::from_millis(800), true), "only once per take");
        assert!(!revive_mic(true, true, false, D::from_secs(5), true), "paused: the mic is off on purpose");
        assert!(!revive_mic(true, false, false, D::from_millis(300), true), "too early to judge");
        assert!(!revive_mic(true, false, false, D::from_secs(5), false), "sound is arriving");
        assert!(!revive_mic(false, false, false, D::from_secs(5), true));
    }

    /// The shortcut went dead if the window closed while a new one was being picked.
    #[test]
    fn a_shortcut_left_paused_by_a_closed_picker_comes_back() {
        use std::time::Duration as D;
        assert!(!shortcut_pick_timed_out(true, Some(D::from_secs(10))));
        assert!(shortcut_pick_timed_out(true, Some(D::from_secs(31))));
        assert!(!shortcut_pick_timed_out(false, Some(D::from_secs(99))));
    }

    /// Esc is released while paused and when idle, so Voxa never steals Esc from other apps.
    #[test]
    fn esc_is_taken_only_while_recording_and_not_paused() {
        let mut f = Flow::new(ready());
        assert!(!esc_wanted(f.state()));
        take(&mut f);
        assert!(esc_wanted(f.state()));
        f.handle(voxa_core::Event::Pause);
        assert!(!esc_wanted(f.state()), "paused: the user works elsewhere");
        f.handle(voxa_core::Event::Resume);
        assert!(esc_wanted(f.state()));
    }
    use voxa_core::flow::Delivery;
    use voxa_core::{Event, Network, Readiness, Session, Target};

    fn ready() -> Readiness {
        Readiness { session: Session::Valid, network: Network::Up, mic: Mic::Granted }
    }
    fn take(f: &mut Flow) -> JobId {
        f.handle(Event::Hotkey { target: Target { app: "A".into(), window: 1 } });
        match f.state() {
            State::Recording { job, .. } => *job,
            s => panic!("{s:?}"),
        }
    }

    /// Hunt 3/12: mic trouble is answered as trouble, silence as silence, never as a Cancel.
    #[test]
    fn every_transcribe_has_an_answer_and_trouble_is_job_scoped() {
        assert_eq!(transcribe_plan(Some(Trouble::MicStopped), Some(0.0), 0.003), Plan::Trouble(Mic::Stopped));
        assert_eq!(transcribe_plan(Some(Trouble::Disk), None, 0.003), Plan::Trouble(Mic::CantSave));
        assert_eq!(transcribe_plan(Some(Trouble::MicStopped), Some(0.2), 0.003), Plan::Upload, "a take with real sound is sent");
        assert_eq!(transcribe_plan(None, Some(0.001), 0.003), Plan::Silence);
        assert_eq!(transcribe_plan(None, Some(0.2), 0.003), Plan::Upload);
    }

    /// Hunt 2: the late answer of a cancelled retry changes nothing, so no "Couldn't send" toast.
    #[test]
    fn a_late_answer_that_changes_nothing_sends_no_toast() {
        let mut f = Flow::new(ready());
        let job = take(&mut f);
        f.handle(Event::Stop);
        f.handle(Event::Transcribed { job, result: Err(TranscribeError::Timeout) });
        f.handle(Event::Action);
        f.handle(Event::Cancel);
        let fx = f.handle(Event::Transcribed { job, result: Err(TranscribeError::Timeout) });
        assert!(!answer_changed_job(&fx, job));
        // A late success keeps the text: worth its "ready" toast.
        f.handle(Event::Retry { job });
        f.handle(Event::Cancel);
        let fx = f.handle(Event::Transcribed { job, result: Ok("hi".into()) });
        assert!(answer_changed_job(&fx, job));
    }

    /// Hunt 17: a take with no speech says so in History, not "Couldn't reach ChatGPT".
    #[test]
    fn no_speech_is_never_filed_as_unreachable() {
        let (_, s) = history_row(&JobState::Failed(TranscribeError::Server(204)), "", false).unwrap();
        assert_eq!(s, Status::Failed(NO_SPEECH.into()));
        let (_, s) = history_row(&JobState::Failed(TranscribeError::Server(500)), "", false).unwrap();
        assert_eq!(s, Status::Failed(NOT_REACHED.into()));
    }

    /// Realworld 5: a take is in History from its first moment, so a forced end never loses it.
    #[test]
    fn a_take_is_in_history_while_recording_and_writing() {
        assert_eq!(history_row(&JobState::Recording, "", false).unwrap().1, Status::Waiting(RECORDING.into()));
        assert_eq!(history_row(&JobState::Transcribing, "", false).unwrap().1, Status::Waiting(WRITING.into()));
        assert_eq!(history_row(&JobState::Transcribing, "", true).unwrap().1, Status::Waiting(WAITING_NETWORK.into()), "held after a failed try");
        // Written out again: its text stays in History meanwhile.
        assert_eq!(history_row(&JobState::Transcribing, "old words", false).unwrap().0, "old words");
        assert!(history_row(&JobState::Discarded, "", false).is_none());
    }

    /// Hunt 13: History's buttons always do something for this run's dictations.
    #[test]
    fn send_now_and_write_it_out_again_are_routed_for_this_runs_dictations() {
        let mut f = Flow::new(ready());
        let pasted = take(&mut f);
        f.handle(Event::Stop);
        f.handle(Event::Transcribed { job: pasted, result: Ok("hi".into()) });
        f.handle(Event::Delivered { job: pasted, result: Delivery::Pasted });
        f.handle(Event::Dismiss);
        assert_eq!(resend_route(&f, pasted), Route::Rewrite);
        let failed = take(&mut f);
        f.handle(Event::Stop);
        f.handle(Event::Transcribed { job: failed, result: Err(TranscribeError::Server(500)) });
        f.handle(Event::Dismiss);
        assert_eq!(resend_route(&f, failed), Route::Retry);
        let now = take(&mut f);
        assert_eq!(resend_route(&f, now), Route::Busy);
        assert_eq!(resend_route(&f, failed), Route::Retry, "while recording too (sent in the background)");
    }

    #[test]
    fn mic_in_use_is_not_reported_as_privacy() {
        assert_eq!(mic_failure(&MicError::InUse("x".into())), (Mic::Stopped, Some(MicNote::InUse)));
        assert_eq!(mic_failure(&MicError::Failed("x".into())).0, Mic::Stopped);
        assert_eq!(mic_failure(&MicError::Blocked("x".into())).0, Mic::Denied);
        let t = strip_override(&State::Blocked(voxa_core::Blocker::MicStopped), None, None, Some(MicNote::InUse)).unwrap();
        assert_eq!(t.title, "Another app is using the microphone");
    }

    /// Hunt 10: a timeout is never retried on its own (ChatGPT may be writing it out already).
    #[test]
    fn a_timeout_is_never_uploaded_again_automatically() {
        assert!(!quick_retry(&Err(TranscribeError::Timeout), true));
        assert!(quick_retry(&Err(TranscribeError::Offline), true));
        assert!(!quick_retry(&Err(TranscribeError::Offline), false), "background takes wait their turn instead");
    }

    /// Esc cancels a recording from any app: the strip says so on a Mac, never when Esc does
    /// nothing, and the Windows strip is unchanged.
    #[test]
    fn the_mac_strip_says_that_esc_cancels_only_while_it_does() {
        assert_eq!(esc_hint(true, true), Some("Esc to cancel"));
        assert_eq!(esc_hint(true, false), None);
        assert_eq!((esc_hint(false, true), esc_hint(false, false)), (None, None));
    }

    /// A scary permission is never asked for: on a Mac the words are copied until the user turns
    /// "Paste for me" on, and that is a success, not a warning.
    #[test]
    fn a_mac_copies_until_the_user_asks_voxa_to_paste() {
        assert!(!pastes_for_user(true, None, || false), "a new user: copy only");
        assert!(pastes_for_user(true, None, || true), "allowed before the setting existed: still pastes");
        assert!(!pastes_for_user(true, Some(false), || true), "off means off, whatever macOS allows");
        assert!(pastes_for_user(true, Some(true), || false), "on, not allowed yet: the strip says so");
        assert!(pastes_for_user(false, Some(false), || false), "Windows always pastes");
        let state = State::Delivered { job: JobId(1) };
        let words = |not_allowed_in| copied_text(&state, Some(&Copied { job: JobId(1), not_allowed_in, reopen: None }), false).unwrap();
        assert_eq!((words(None).title.as_str(), words(None).detail), ("Copied, press Cmd+V", None));
        assert_eq!(words(Some("Notes".into())).detail.as_deref(), Some("Voxa isn't allowed to paste in Notes"));
        assert!(copied_text(&state, None, true).is_none(), "pasted: the usual words");
        assert!(copied_text(&State::NeedsYou(Problem::SignInToSend { job: JobId(1) }), None, true).is_none());
        let paste = |allowed, page| finish_text(Finish::Paste, Typing::Off, allowed, page);
        assert!(paste(false, "System & App Protection Override").contains("only the apps you dictate into"));
        assert!(!paste(false, "Accessibility").contains("only the apps"), "before 27.3 it is all or nothing");
        assert_eq!(paste(true, "Accessibility"), "Voxa presses Cmd+V for you.", "and then it covers every app");
        assert_eq!([access_page(false, Some(15)), access_page(false, Some(27)), access_page(true, Some(27)), access_page(false, None)], ["Accessibility", "Device Control and Data Access", "System & App Protection Override", "Accessibility"]);
        // Nothing asks macOS for the permission at start; only the setting and the strip's button do.
        let main = include_str!("main.rs");
        assert!(!main.contains(concat!("can_", "paste()")));
        assert_eq!(main.matches(concat!("os::ask_to_", "paste()")).count(), 1);
    }

    /// macOS drops the keys of an app it doesn't allow to paste: said on the strip, with a way to
    /// the setting, and offered again as soon as it is allowed.
    #[test]
    fn a_paste_macos_blocks_is_never_reported_as_pasted() {
        let state = State::NeedsYou(Problem::PasteFailed { job: JobId(3) });
        let words = |job, allowed| strip_override(&state, None, Some(PasteAccess { job: JobId(job), allowed }), None);
        let blocked = words(3, false).unwrap();
        assert_eq!((blocked.action.as_deref(), blocked.dismissable), (Some("Open settings"), true));
        assert!(blocked.detail.unwrap().contains("It's copied, press Cmd+V"));
        assert_eq!(words(3, true).unwrap().action.as_deref(), Some("Paste"));
        assert!(words(4, false).is_none(), "an older dictation's answer says nothing about this one");
        // Checked for the app in front, before any key is sent and whatever happens to the clipboard.
        let mac = include_str!("mac.rs");
        let paste = &mac[mac.find("pub fn paste_here(").unwrap()..];
        let (check, keys) = (paste.find("if !may_paste_into(front)").unwrap(), paste.find("new_keyboard_event").unwrap());
        assert!(check < keys && paste[check..keys].contains("PasteResult::NoAccess"));
    }

    /// Realworld 13: a paste into an admin window is reported as refused, with its own words.
    #[test]
    fn a_paste_into_an_admin_window_is_never_reported_as_pasted() {
        let medium = 0x2000;
        assert!(paste_refused(medium, Integrity::Level(HIGH)));
        assert!(paste_refused(medium, Integrity::Hidden));
        assert!(!paste_refused(medium, Integrity::Level(medium)));
        assert!(!paste_refused(medium, Integrity::Level(0x1000)), "a low (sandboxed) app accepts it");
        assert!(!paste_refused(HIGH, Integrity::Hidden), "an elevated Voxa can paste there");
        assert!(!paste_refused(medium, Integrity::Unknown));
        let t = strip_override(&State::NeedsYou(Problem::PasteFailed { job: JobId(3) }), Some(JobId(3)), None, None).unwrap();
        assert_eq!((t.title.as_str(), t.detail.as_deref()), ("Couldn't paste into this window", Some("It's copied, press Ctrl+V")));
        assert!(strip_override(&State::NeedsYou(Problem::PasteFailed { job: JobId(4) }), Some(JobId(3)), None, None).is_none());
    }

    /// Hunt 21: a check that read the old session never replaces a newer refreshed one.
    #[test]
    fn a_session_check_never_restores_an_older_cookie() {
        let mut s: SessionSlot<&str> = SessionSlot::default();
        s.adopt_checked(s.version(), Some("v1"));
        let started = s.version();
        s.adopt_refreshed("v2"); // an upload got a refreshed sign-in meanwhile
        s.adopt_checked(started, Some("v1"));
        assert_eq!(s.session, Some("v2"));
        // A check that started after it is adopted.
        let started = s.version();
        s.adopt_checked(started, Some("v3"));
        assert_eq!(s.session, Some("v3"));
    }

    /// Hunt 22: a second rebuild while one runs is refused, so the first's window isn't leaked.
    #[test]
    fn only_one_strip_rebuild_runs_at_a_time() {
        let mut r = Rebuild::default();
        assert!(r.begin());
        assert!(!r.begin());
        r.end();
        assert!(r.begin());
    }

    /// Hunt 20: Send now in the first second waits for the check instead of opening sign-in.
    #[test]
    fn send_now_before_the_first_check_never_opens_sign_in() {
        assert_eq!(without_session(Session::Unknown), NoSession::WaitForCheck);
        assert_eq!(without_session(Session::Expired), NoSession::SignIn);
    }

    /// The Mac's room (-38 to -35 dB on the built-in mic) drew a line two thirds as tall as speech.
    #[test]
    fn a_mac_room_draws_a_flat_line_and_a_voice_does_not() {
        let meter = |db: f32| ((db + 52.0) / 28.0).clamp(0.0, 1.0);
        let hum = |i: usize| meter([-37.0, -36.0, -38.0, -35.5][i % 4]);
        // Below this the ink line is flat (GATE in main.rs).
        let gate = 0.14;
        let mut room = Room::default();
        // From the very first tick, and still after 20 s of silence.
        assert!((0..500).all(|i| room.voice(hum(i), true) < gate));
        // Normal speech (-29 dB) with gaps, for a minute: the words stay well above flat.
        for i in 0..1500 {
            let talking = i % 10 < 7;
            let v = room.voice(if talking { meter(-29.0) } else { hum(i) }, true);
            assert_eq!(v > gate, talking, "tick {i}: {v}");
        }
        // The next take starts knowing the room; a quieter mic is learned within a few seconds.
        room.new_take();
        assert!(room.voice(hum(0), true) < gate);
        for _ in 0..250 {
            room.voice(meter(-50.0), true);
        }
        assert!(room.voice(meter(-38.0), true) > gate, "soft speech on a quiet mic shows");
        // Steady loud speech without a gap never flattens.
        assert!((0..1500).all(|_| room.voice(1.0, true) > gate));
        // Windows: untouched.
        assert_eq!(room.voice(0.5, false), 0.5);
    }

    /// ChatGPT sent back no text for two takes full of speech, and Voxa blamed the microphone.
    #[test]
    fn a_blank_reply_to_speech_is_a_response_error_that_can_be_sent_again() {
        let blank = || Ok::<_, TranscribeError>(" ".to_string());
        assert_eq!(blank_is_an_error(blank(), true, || true), Err(BLANK_REPLY));
        assert_eq!(blank_is_an_error(blank(), true, || false), blank(), "real silence stays no speech");
        assert_eq!(blank_is_an_error(blank(), false, || panic!("Windows never looks")), blank());
        assert_eq!(blank_is_an_error(Ok("hi".into()), true, || panic!("not needed")), Ok("hi".into()));

        let mut f = Flow::new(voxa_core::Readiness { session: Session::Valid, network: voxa_core::Network::Up, mic: Mic::Granted });
        f.handle(voxa_core::Event::Hotkey { target: voxa_core::Target { app: "Notes".into(), window: 1 } });
        let State::Recording { job, .. } = *f.state() else { panic!("not recording") };
        f.handle(voxa_core::Event::Stop);
        // Again and again: every blank reply offers another try, and the recording stays.
        for _ in 0..5 {
            f.handle(voxa_core::Event::Transcribed { job, result: Err(BLANK_REPLY) });
            let t = blank_reply_text(&f, true).unwrap();
            assert_eq!((t.title.as_str(), t.action.as_deref()), ("Response error. Please try again", Some("Try again")));
            assert!(blank_reply_text(&f, false).is_none(), "Windows keeps its words");
            let fx = f.handle(voxa_core::Event::Action);
            assert!(fx.contains(&Effect::Transcribe { job }), "{fx:?}");
        }
        assert_eq!((failed_word(&BLANK_REPLY, true), failed_word(&BLANK_REPLY, false)), (NO_REPLY, NOT_REACHED));
        assert_eq!(failed_word(&TranscribeError::Timeout, true), NOT_REACHED);
    }

    /// Words appeared in WhatsApp with "Paste for me" off, because "Type for me" was a second switch.
    #[test]
    fn a_mac_has_one_choice_for_what_happens_when_you_finish() {
        let mut s = crate::store::Settings::default();
        for want in [Finish::Type, Finish::Paste, Finish::Copy, Finish::Paste, Finish::Type, Finish::Copy] {
            want.choose(&mut s);
            assert!(!(s.type_for_me && s.paste_for_me == Some(true)));
            assert_eq!(Finish::now(s.type_for_me, pastes_for_user(true, s.paste_for_me, || true)), want, "whatever macOS allows");
        }
        assert!(finish_text(Finish::Copy, Typing::On, true, "").contains("Nothing is put in for you"));
        // Where it can't type, it copies: it never falls back to pasting.
        assert_eq!(Finish::now(true, true), Finish::Type);
    }

    /// "Type for me" says plainly when an app has to be reopened, and what is left to set up.
    #[test]
    fn typing_falls_back_with_the_right_words() {
        assert_eq!(NotTyped::from_reply("typed"), Ok(()));
        assert_eq!(NotTyped::from_reply("new"), Err(NotTyped::AppNotConnected));
        assert_eq!(NotTyped::from_reply("elsewhere"), Err(NotTyped::NoField));
        // No answer, a refusal or an unknown word is never "typed".
        assert!(["", "refused", "bad", "typedd"].iter().all(|r| NotTyped::from_reply(r) == Err(NotTyped::Failed)));

        let state = State::Delivered { job: JobId(1) };
        let copied = |reopen: Option<&str>| copied_text(&state, Some(&Copied { job: JobId(1), not_allowed_in: None, reopen: reopen.map(Into::into) }), true).unwrap();
        assert_eq!(copied(Some("VS Code")).detail.unwrap(), "To let Voxa type in VS Code, quit it and open it again");
        assert_eq!((copied(None).title.as_str(), copied(None).detail), ("Copied, press Cmd+V", None));

        assert!(finish_text(Finish::Type, Typing::Off, false, "").contains("One step left"));
        assert!(!finish_text(Finish::Type, Typing::On, false, "").contains("One step left"));

        let mut f = Flow::new(voxa_core::Readiness { session: Session::Valid, network: voxa_core::Network::Up, mic: Mic::Granted });
        f.handle(voxa_core::Event::Hotkey { target: voxa_core::Target { app: "Notes".into(), window: 1 } });
        let State::Recording { job, .. } = *f.state() else { panic!("not recording") };
        f.handle(voxa_core::Event::Stop);
        f.handle(voxa_core::Event::Transcribed { job, result: Ok("hi".into()) });
        assert!(typed_text(&f, Some(job)).is_none(), "not yet");
        f.handle(voxa_core::Event::Delivered { job, result: voxa_core::flow::Delivery::Pasted });
        assert_eq!(typed_text(&f, Some(job)).unwrap().title, "Typed in Notes");
        assert!(typed_text(&f, None).is_none() && typed_text(&f, Some(JobId(99))).is_none());
    }
}
