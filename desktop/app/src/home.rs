//! The Voxa window (docs/ui-mocks/v7.1-native.html, "Windows · the window"): History is the home
//! page, with what needs you on top as InfoBars, then a one-line ready status, then the days.
//! Insights and Settings are their own pages. A guided setup runs on first launch.

use gpui::{
    AnyElement, ClickEvent, ClipboardItem, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, Render, SharedString, Window, div,
    prelude::*, px, rgb, rgba,
};

use crate::store::{self, Settings, Status};
use crate::theme::p;
use crate::input::TextInput;

mod greet_view;
mod tour;
use tour::Tour;
use crate::remote::Backend as Voxa;
use crate::link::Command;
use voxa_core::{Blocker, Network, Session};

/// macOS: the page where Voxa is allowed to paste (the bar after an update that changed the signature).
fn open_accessibility() {
    #[cfg(target_os = "macos")]
    crate::os::open_accessibility_settings();
}


// Segoe Fluent Icons code points, each followed by Microsoft's name for its glyph. The pair is
// checked (the test below and the icons lint): E88C, LanguageCht, drew a Chinese character, not a gift.
// macOS draws the same code points from its own font (os::ICON_FONT): a new icon goes there too.
const I_HISTORY: char = '\u{E81C}'; // History
const I_HOME: char = '\u{E80F}'; // Home
const I_WORDS: char = '\u{E82D}'; // Dictionary
const I_EDIT: char = '\u{E70F}'; // Edit
const I_BACK: char = '\u{E72B}'; // Back
const I_ARROW: char = '\u{E72A}'; // Forward
const I_PREV: char = '\u{E76B}'; // ChevronLeft
const I_NEXT: char = '\u{E76C}'; // ChevronRight
const I_INSIGHTS: char = '\u{E9D2}'; // AreaChart
const I_SETTINGS: char = '\u{E713}'; // Settings
const I_COPY: char = '\u{E8C8}'; // Copy
const I_SEARCH: char = '\u{E721}'; // Search
const I_ACCOUNT: char = '\u{E77B}'; // Contact
const I_KEYBOARD: char = '\u{E765}'; // KeyboardClassic
const I_MIC: char = '\u{E720}'; // Microphone
const I_KEEP: char = '\u{E72E}'; // Lock
const I_DELETE: char = '\u{E74D}'; // Delete
const I_POWER: char = '\u{E7E8}'; // PowerButton
const I_CLOSE: char = '\u{E711}'; // Cancel
const I_CHECK: char = '\u{E73E}'; // CheckMark
const I_DOWN: char = '\u{E70D}'; // ChevronDown
const I_UP: char = '\u{E70E}'; // ChevronUp
const I_TEXT: char = '\u{E8D2}'; // Font
const I_SEND: char = '\u{E724}'; // Send
const I_PLAY: char = '\u{E768}'; // Play
const I_STOP: char = '\u{E71A}'; // Stop
const I_RETRY: char = '\u{E72C}'; // Refresh
const I_FOLDER: char = '\u{E838}'; // FolderOpen
const I_SORT: char = '\u{E8CB}'; // Sort
const I_GIFT: char = '\u{F133}'; // GiftboxOpen
const I_WAIT: char = '\u{E916}'; // Stopwatch
const I_INFO: char = '\u{E946}'; // Info
const I_PREV_MONTH: char = '\u{E892}'; // Previous
const I_NEXT_MONTH: char = '\u{E893}'; // Next
const I_POINTER: char = '\u{E7C9}'; // TouchPointer
const I_COLOR: char = '\u{E790}'; // Color
const I_SYNC: char = '\u{E895}'; // Sync
const I_HELP: char = '\u{E897}'; // Help
const I_DOCUMENT: char = '\u{E8A5}'; // Document

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Home,
    History,
    Insights,
    Settings,
    Words,
    /// One dictation, opened from History or Home.
    Detail(u64),
    /// Settings, Open source licences.
    Licences,
}

pub struct Home {
    voxa: Entity<Voxa>,
    pub page: Page,
    focus: FocusHandle,
    /// Entry whose Copy button was just pressed.
    copied: Option<u64>,
    /// Waiting for the user to press a new shortcut.
    capturing: bool,
    hotkey_error: Option<String>,
    confirm_delete: bool,
    search: String,
    search_active: bool,
    dismissed: Vec<&'static str>,
    /// The walkthrough, while it runs.
    tour: Option<Tour>,
    /// Where tour targets are drawn (measured each frame).
    marks: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<&'static str, gpui::Bounds<gpui::Pixels>>>>,
    app_filter: Option<String>,
    status_filter: StatusFilter,
    oldest_first: bool,
    /// Entry whose recording is playing.
    playing: Option<u64>,
    /// Entry whose Delete was pressed once (press again to delete).
    confirm_entry: Option<u64>,
    range: Range,
    /// Custom range (local dates).
    custom: (chrono::NaiveDate, chrono::NaiveDate),
    fix_from: Entity<TextInput>,
    fix_to: Entity<TextInput>,
    snip_from: Entity<TextInput>,
    snip_to: Entity<TextInput>,
    edit_box: Entity<TextInput>,
    /// The dictation being edited on its detail page.
    editing: Option<u64>,
    /// After an edit: offer to always fix what changed (from, to).
    suggestion: Option<(String, String)>,
    /// When playback started, to draw progress.
    play_started: Option<(std::time::Instant, f32)>,
    /// Microphones listed while the picker in Settings is open.
    mic_picker: Option<Vec<String>>,
    chart_metric: Metric,
    /// The bar clicked in the Insights chart.
    chart_pick: Option<usize>,
    /// The OS is in dark mode (read at start, on a system change and when Appearance changes).
    os_dark: bool,
    /// The Appearance choice and OS mode the window was last coloured for.
    drawn_with: Option<(store::Appearance, bool)>,
    /// Home's greeting and doodle, picked when Home opens.
    greet: Option<greet_view::Greet>,
    /// The window's width at the last render: Home's hero or the stacked band (greet_view).
    view_w: f32,
    /// The written splash, on a cold open of the window.
    splash: Option<greet_view::SplashRun>,
    /// Open source licences: the libraries whose licence text is open.
    licence_open: std::collections::HashSet<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum Metric {
    Words,
    Dictations,
    Minutes,
}

impl Metric {
    fn of(self, b: &store::Bucket) -> f32 {
        match self {
            Metric::Words => b.words as f32,
            Metric::Dictations => b.dictations as f32,
            Metric::Minutes => b.secs / 60.0,
        }
    }
    fn tick(self, v: f32) -> String {
        match self {
            Metric::Minutes => format!("{} min", v.round() as u32),
            _ if v >= 10_000.0 => format!("{}K", (v / 1000.0).round() as u32),
            _ => fmt_thousands(v.round() as usize),
        }
    }
    fn value(self, b: &store::Bucket) -> String {
        match self {
            Metric::Words => format!("{} words", fmt_thousands(b.words)),
            Metric::Dictations => format!("{} dictation{}", fmt_thousands(b.dictations), if b.dictations == 1 { "" } else { "s" }),
            Metric::Minutes => talk_time(b.secs),
        }
    }
}

/// "45 s", "12 min", "1h 5m" of talking.
fn talk_time(secs: f32) -> String {
    let m = (secs / 60.0).round() as u32;
    if secs < 60.0 { format!("{} s talking", secs.round() as u32) } else if m >= 60 { format!("{}h {}m talking", m / 60, m % 60) } else { format!("{m} min talking") }
}

/// Tooltip for a chart bar: the value leads, the period follows.
struct BarTip {
    value: String,
    period: String,
    extra: String,
}

impl Render for BarTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(8.))
            .rounded(px(6.))
            .bg(rgb(p().card))
            .border_1()
            .border_color(rgba(p().line_strong_a))
            .shadow_md()
            .font_family(crate::os::UI_FONT)
            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(p().text)).child(self.value.clone()))
            .child(div().text_size(px(12.)).text_color(rgb(p().muted)).child(self.period.clone()))
            .when(!self.extra.is_empty(), |d| d.child(div().mt(px(2.)).text_size(px(12.)).text_color(rgb(p().muted)).child(self.extra.clone())))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Range {
    Days7,
    Days30,
    ThisMonth,
    Days90,
    ThisYear,
    All,
    Custom,
}

impl Range {
    const ALL: [(Range, &'static str); 7] = [
        (Range::Days7, "7 days"),
        (Range::Days30, "30 days"),
        (Range::ThisMonth, "This month"),
        (Range::Days90, "90 days"),
        (Range::ThisYear, "This year"),
        (Range::All, "All time"),
        (Range::Custom, "Custom"),
    ];
}

#[derive(Clone, Copy, PartialEq)]
enum StatusFilter {
    All,
    NotPasted,
    NotSent,
}

impl Home {
    pub fn new(voxa: Entity<Voxa>, page: Page, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&voxa, |_, _, cx| cx.notify()).detach();
        let input = |ph: &str, cx: &mut Context<Self>| cx.new(|cx| TextInput::new(ph, cx));
        let (fix_from, fix_to) = (input("When it writes", cx), input("Write instead", cx));
        let (snip_from, snip_to) = (input("When I say", cx), input("Type this", cx));
        let edit_box = input("", cx);
        let focus = cx.focus_handle();
        window.focus(&focus);
        let mut me = Self {
            voxa,
            page: Page::History,
            focus,
            copied: None,
            capturing: false,
            hotkey_error: None,
            confirm_delete: false,
            search: String::new(),
            search_active: false,
            dismissed: Vec::new(),
            tour: None,
            marks: Default::default(),
            app_filter: None,
            status_filter: StatusFilter::All,
            oldest_first: false,
            playing: None,
            confirm_entry: None,
            range: Range::Days7,
            custom: {
                let t = chrono::Local::now().date_naive();
                (t - chrono::Duration::days(29), t)
            },
            fix_from,
            fix_to,
            snip_from,
            snip_to,
            edit_box,
            editing: None,
            suggestion: None,
            play_started: None,
            mic_picker: None,
            chart_metric: Metric::Words,
            chart_pick: None,
            os_dark: crate::theme::os_is_dark(cx.window_appearance()),
            drawn_with: None,
            greet: None,
            view_w: 0.0,
            splash: None,
            licence_open: Default::default(),
        };
        // The system switched light/dark: follow it (if Appearance says so).
        cx.observe_window_appearance(window, |this, window, cx| {
            this.os_dark = crate::theme::os_is_dark(cx.window_appearance());
            this.drawn_with = None;
            this.sync_theme(window, cx);
            // GPUI resets the caption's dark flag after telling us; set ours again just after.
            if let Some(h) = crate::os::window_ptr(window) {
                let h = h as usize;
                cx.spawn(async move |_, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
                    let t = crate::theme::p();
                    crate::os::window_caption(h as _, t.dark, t.caption, t.caption_text);
                })
                .detach();
            }
            cx.notify();
        })
        .detach();
        me.sync_theme(window, cx);
        me.go(page, cx);
        me
    }

    pub fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.capturing {
            self.stop_capture(cx);
        }
        self.confirm_delete = false;
        if self.mic_picker.take().is_some() && self.tour.is_none() {
            self.voxa.update(cx, |v, cx| v.mic_test(false, cx));
        }
        if !matches!(page, Page::Detail(_)) {
            self.editing = None;
            self.suggestion = None;
        }
        if page == Page::Home && self.page != Page::Home {
            self.greet = None; // picked again when Home opens
        }
        if page == Page::Licences && self.page != Page::Licences {
            self.licence_open.clear();
        }
        self.page = page;
        cx.notify();
    }

    /// Picks the palette from the Appearance setting (and the OS for "System") and colours the
    /// caption bar to match. Cheap when nothing changed; runs before every frame.
    fn sync_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choice = self.voxa.read(cx).settings.appearance;
        if self.drawn_with.is_some_and(|(c, _)| c != choice) {
            // The choice changed: the OS may have switched meanwhile without telling a window
            // that was held light or dark (macOS).
            self.os_dark = crate::theme::os_is_dark(cx.window_appearance());
        }
        let now = (choice, self.os_dark);
        if self.drawn_with == Some(now) {
            return;
        }
        self.drawn_with = Some(now);
        crate::theme::apply(choice, self.os_dark);
        if let Some(h) = crate::os::window_ptr(window) {
            let t = crate::theme::p();
            crate::os::window_follows(h, choice == store::Appearance::System, t.dark);
            crate::os::window_caption(h, t.dark, t.caption, t.caption_text);
        }
    }

    fn stop_capture(&mut self, cx: &mut Context<Self>) {
        self.capturing = false;
        self.voxa.update(cx, |v, _| v.pause_hotkey(false));
    }

    fn on_key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.skip_splash(cx) {
            return;
        }
        let k = &ev.keystroke;
        if self.capturing {
            if k.key == "escape" && !k.modifiers.control && !k.modifiers.alt {
                self.stop_capture(cx);
                cx.notify();
                return;
            }
            match shortcut_from(&k.modifiers, &k.key) {
                Some(s) => {
                    self.stop_capture(cx);
                    let r = self.voxa.update(cx, |v, cx| v.set_hotkey(&s, cx));
                    self.hotkey_error = r.err();
                }
                None => self.hotkey_error = Some(crate::os::SHORTCUT_RULE.into()),
            }
            cx.notify();
            return;
        }
        if self.page == Page::History && self.search_active {
            match k.key.as_str() {
                "escape" => {
                    self.search.clear();
                    self.search_active = false;
                }
                "backspace" => {
                    self.search.pop();
                }
                _ if !k.modifiers.control && !k.modifiers.alt => {
                    if let Some(c) = k.key_char.as_ref() {
                        self.search.push_str(c);
                    }
                }
                _ => {}
            }
            cx.notify();
        }
    }
}

/// "Ctrl+Alt+Space" from a GPUI keystroke; None unless it has Ctrl or Alt and a usable key.
pub fn shortcut_from(m: &gpui::Modifiers, key: &str) -> Option<String> {
    if !(m.control || m.alt) {
        return None;
    }
    let key = match key {
        "space" => "Space".to_string(),
        k if k.len() == 1 && k.chars().all(|c| c.is_ascii_alphanumeric()) => k.to_uppercase(),
        k if k.starts_with('f') && k[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) => k.to_uppercase(),
        _ => return None,
    };
    let mut parts = Vec::new();
    if m.control {
        parts.push("Ctrl");
    }
    if m.alt {
        parts.push("Alt");
    }
    if m.shift {
        parts.push("Shift");
    }
    let mut s = parts.join("+");
    s.push('+');
    s.push_str(&key);
    s.parse::<global_hotkey::hotkey::HotKey>().ok().map(|_| s)
}

// ── building blocks ───────────────────────────────────────────────────────

fn icon(c: char, size: f32) -> gpui::Div {
    div().font_family(crate::os::ICON_FONT).text_size(px(size)).child(c.to_string())
}

/// The exclamation mark of a warning, drawn as a vector (a bar and a dot) in `color`. Never a
/// font glyph: "!" is not in Segoe Fluent Icons and showed as an empty box.
fn alert_mark(size: f32, color: u32) -> gpui::Div {
    let color: gpui::Hsla = rgb(color).into();
    div().size(px(size)).flex_none().child(
        gpui::canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                let (x, top, h) = (b.center().x, b.origin.y, b.size.height);
                let w = h * 0.16;
                let mut bar = gpui::PathBuilder::fill();
                bar.move_to(gpui::point(x - w / 2., top + h * 0.08));
                bar.line_to(gpui::point(x + w / 2., top + h * 0.08));
                bar.line_to(gpui::point(x + w / 2., top + h * 0.62));
                bar.line_to(gpui::point(x - w / 2., top + h * 0.62));
                bar.close();
                if let Ok(p) = bar.build() {
                    window.paint_path(p, color);
                }
                let mut dot = gpui::PathBuilder::fill();
                let (cy, r) = (top + h * 0.82, h * 0.1);
                for i in 0..=16 {
                    let a = i as f32 / 16. * std::f32::consts::TAU;
                    let q = gpui::point(x + r * a.cos(), cy + r * a.sin());
                    if i == 0 { dot.move_to(q) } else { dot.line_to(q) }
                }
                if let Ok(p) = dot.build() {
                    window.paint_path(p, color);
                }
            },
        )
        .size_full(),
    )
}

fn card() -> gpui::Div {
    div().flex().items_center().gap(px(16.)).px(px(16.)).py(px(12.)).min_h(px(64.)).bg(rgb(p().card)).border_1().border_color(rgba(p().card_border_a)).rounded(px(4.))
}

fn section(title: impl Into<SharedString>) -> gpui::Div {
    div().mt(px(24.)).mb(px(8.)).text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(title.into())
}

fn wbtn(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, accent: bool) -> gpui::Stateful<gpui::Div> {
    let t = p();
    let (bg, fg, hover) = if accent { (t.accent, t.on_accent, t.accent_hover) } else { (t.card, t.text, t.hover) };
    div()
        .id(id.into())
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(32.))
        .px(px(12.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgba(p().line_a))
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_size(px(14.))
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(hover)))
        .child(label.into())
}

fn keycaps(shortcut: &str) -> gpui::Div {
    div().flex().gap(px(4.)).children(shortcut.split('+').map(|k| {
        div()
            .h(px(24.))
            .min_w(px(24.))
            .px(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .bg(rgb(p().card))
            .border_1()
            .border_b_2()
            .border_color(rgba(p().line_input_a))
            .text_size(px(12.))
            .child(k.to_string())
    }))
}

fn toggle(id: &'static str, on: bool) -> gpui::Stateful<gpui::Div> {
    let knob = div().size(px(12.)).rounded_full().bg(rgb(if on { p().on_accent } else { p().toggle_knob_off }));
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(12.))
        .cursor_pointer()
        .text_size(px(14.))
        .child(if on { "On" } else { "Off" })
        .child(
            div()
                .w(px(40.))
                .h(px(20.))
                .rounded(px(10.))
                .px(px(4.))
                .flex()
                .items_center()
                .when(on, |d| d.justify_end().bg(rgb(p().accent)))
                .when(!on, |d| d.bg(rgb(p().card)).border_1().border_color(rgba(p().toggle_line_a)))
                .child(knob),
        )
}

/// The app's badge, with the browser's icon in the corner when the app is a site in a tab.
fn app_badge_via(app: &str, via: Option<&str>, size: f32) -> gpui::Div {
    let base = app_badge(app, size);
    match via.map(crate::os::icon_file).filter(|f| f.exists()) {
        Some(f) => div().relative().size(px(size)).flex_none().child(base).child(
            div()
                .absolute()
                .right(px(-5.))
                .bottom(px(-5.))
                .size(px(size * 0.55))
                .rounded_full()
                .bg(rgb(p().card))
                .flex()
                .items_center()
                .justify_center()
                .child(gpui::img(f).size(px(size * 0.45))),
        ),
        None => base,
    }
}

/// The app's real icon (cached from its exe), or a coloured square with its initial.
fn app_badge(app: &str, size: f32) -> gpui::Div {
    let file = crate::os::icon_file(app);
    if file.exists() {
        return div().size(px(size)).flex_none().child(gpui::img(file).size(px(size)));
    }
    const COLORS: [u32; 10] = [0x0078D4, 0x8F4C2C, 0x107C10, 0xC239B3, 0x5B5FC7, 0xCA5010, 0x038387, 0x8764B8, 0x486860, 0xE3008C];
    let known = [
        ("whatsapp", 0x25D366), ("slack", 0x4A154B), ("gmail", 0xEA4335), ("outlook", 0x0F6CBD), ("vs code", 0x007ACC), ("visual studio", 0x68217A),
        ("notion", 0x191919), ("chrome", 0x1A73E8), ("edge", 0x0C59A4), ("firefox", 0xE66000), ("teams", 0x5B5FC7), ("discord", 0x5865F2),
        ("word", 0x185ABD), ("excel", 0x107C41), ("powerpoint", 0xC43E1C), ("notepad", 0x2B579A), ("telegram", 0x229ED9), ("chatgpt", 0x10A37F),
        ("claude", 0xD97757), ("youtube", 0xFF0000), ("github", 0x24292F), ("linkedin", 0x0A66C2), ("google docs", 0x4285F4), ("google sheets", 0x0F9D58),
        ("google meet", 0x00897B), ("reddit", 0xFF4500), ("figma", 0xF24E1E), ("instagram", 0xE1306C), ("jira", 0x0052CC), ("messenger", 0x0084FF),
        ("gemini", 0x4285F4), ("perplexity", 0x20808D), ("brave", 0xFB542B),
    ];
    let lower = app.to_lowercase();
    let brand = known.iter().find(|(k, _)| lower.contains(k)).map(|(_, c)| *c);
    let h = app.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    let letter = app.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
    div()
        .size(px(size))
        .flex_none()
        .rounded(px(6.))
        .bg(rgb(brand.unwrap_or(COLORS[(h % 10) as usize])))
        .text_color(rgb(crate::theme::on_color(brand.unwrap_or(COLORS[(h % 10) as usize]))))
        .text_size(px(size * 0.5))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(letter)
}

enum Bar {
    Error,
    Warning,
    /// News, not a problem (an update): the card colour with the accent mark.
    Info,
}

fn info_bar(kind: Bar, title: &str, body: &str, action: Option<AnyElement>, close: Option<AnyElement>) -> gpui::Div {
    let (bg, dot) = match kind {
        Bar::Error => (p().error_bar, p().error_glyph),
        Bar::Warning => (p().warn_bar, p().warn_glyph),
        Bar::Info => (p().card, p().accent),
    };
    div()
        .flex()
        .items_start()
        .gap(px(12.))
        .mt(px(8.))
        .pl(px(14.))
        .pr(px(8.))
        .py(px(12.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgba(p().card_border_a))
        .bg(rgb(bg))
        .child(
            div()
                .mt(px(2.))
                .size(px(16.))
                .flex_none()
                .rounded_full()
                .bg(rgb(dot))
                .text_color(rgb(if matches!(kind, Bar::Info) { p().on_accent } else { p().bar_mark }))
                .flex()
                .items_center()
                .justify_center()
                .child(match kind {
                    Bar::Error => icon(I_CLOSE, 8.).into_any_element(),
                    Bar::Warning => alert_mark(10., p().bar_mark).into_any_element(),
                    Bar::Info => icon(I_INFO, 9.).into_any_element(),
                }),
        )
        .child(
            div()
                .flex_1()
                // macOS: the text wraps rather than pushing the button off a narrow window.
                .map(|d| if cfg!(target_os = "macos") { d.min_w(px(0.)) } else { d })
                .text_size(px(14.))
                .line_height(px(20.))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
                .child(div().child(body.to_string())),
        )
        .children(action)
        .children(close)
}

fn time_label(e: &store::Entry) -> String {
    e.local_time().format("%H:%M").to_string()
}

fn secs_label(secs: f32) -> String {
    let s = secs.round() as u32;
    if s < 60 { format!("{s} second{}", if s == 1 { "" } else { "s" }) } else { format!("{}:{:02}", s / 60, s % 60) }
}

// ── pages ────────────────────────────────────────────────────────────────

impl Home {
    fn nav_item(&self, id: &'static str, glyph: char, label: &'static str, page: Page, cx: &mut Context<Self>) -> AnyElement {
        // The licences page belongs to Settings.
        let on = self.page == page || (page == Page::Settings && self.page == Page::Licences);
        div()
            .id(id)
            .relative()
            .h(px(36.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(14.))
            .rounded(px(4.))
            .text_size(px(14.))
            .cursor_pointer()
            .when(on, |d| d.bg(rgba(p().nav_sel_a)))
            .hover(|s| s.bg(rgba(p().nav_hover_a)))
            .when(on, |d| d.child(div().absolute().left_0().top(px(9.)).w(px(3.)).h(px(18.)).rounded(px(2.)).bg(rgb(p().accent))))
            .child(icon(glyph, 16.))
            .child(label)
            .child(self.mark(id))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go(page, cx)))
            .into_any_element()
    }

    fn history(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let query = self.search.clone();
        let (r, shortcut, _waiting, _waiting_live, entries) = {
            let v = self.voxa.read(cx);
            let waiting: Vec<u64> = v
                .history
                .entries
                .iter()
                .filter(|e| e.unsent() && !v.is_live(e.id) && e.audio.as_ref().is_some_and(|a| a.exists()))
                .map(|e| e.id)
                .collect();
            let waiting_live = v.history.entries.iter().filter(|e| matches!(e.status, Status::Waiting(_)) && v.is_live(e.id)).count();
            let entries: Vec<store::Entry> = v.history.search(&query).into_iter().cloned().collect();
            (v.readiness(), v.settings.hotkey.clone(), waiting, waiting_live, entries)
        };
        let mut out: Vec<AnyElement> = vec![div().text_size(px(28.)).line_height(px(36.)).font_weight(FontWeight::SEMIBOLD).child("History").into_any_element()];
        out.extend(self.needs_you(cx));
        // One-line ready status.
        let ready = r.blocker().is_none() && r.session == Session::Valid;
        let status = if ready {
            div().flex().items_center().gap(px(10.)).child(icon(I_CHECK, 14.).text_color(rgb(p().good))).child("Ready. Press").child(keycaps(&shortcut)).child("in any app to dictate.")
        } else if r.session == Session::Unknown {
            div().child("Checking your ChatGPT sign-in...")
        } else {
            div().flex().items_center().gap(px(10.)).child("Shortcut:").child(keycaps(&shortcut))
        };
        out.push(div().mt(px(14.)).text_size(px(14.)).text_color(rgb(p().body)).child(status).into_any_element());

        // Toolbar: search, sort, app and status filters.
        let today = chrono::Local::now().date_naive();
        let all_count = entries.len();
        let mut apps: Vec<(String, usize)> = Vec::new();
        for e in &entries {
            match apps.iter_mut().find(|(a, _)| *a == e.app) {
                Some((_, n)) => *n += 1,
                None => apps.push((e.app.clone(), 1)),
            }
        }
        apps.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut entries: Vec<store::Entry> = entries
            .into_iter()
            .filter(|e| self.app_filter.as_ref().is_none_or(|a| *a == e.app))
            .filter(|e| match self.status_filter {
                StatusFilter::All => true,
                StatusFilter::NotPasted => e.status == Status::Ready,
                StatusFilter::NotSent => matches!(e.status, Status::Waiting(_) | Status::Failed(_)),
            })
            .collect();
        if self.oldest_first {
            entries.reverse();
        }
        let words: usize = entries.iter().map(|e| e.words()).sum();

        let search_box = div()
            .id("search")
            .h(px(32.))
            .w(px(300.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(4.))
            .bg(rgb(p().card))
            .border_1()
            .border_color(rgba(if self.search_active { p().accent << 8 | 0xFF } else { p().line_soft_a }))
            .border_b_2()
            .text_size(px(14.))
            .cursor_text()
            .child(icon(I_SEARCH, 12.).text_color(rgb(p().muted)))
            .child(if query.is_empty() && !self.search_active {
                div().text_color(rgb(p().muted)).child("Search words or apps")
            } else {
                div().text_color(rgb(p().text)).child(format!("{query}{}", if self.search_active { "|" } else { "" }))
            })
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.search_active = true;
                window.focus(&this.focus);
                cx.notify();
            }));
        let sort = wbtn("sort", if self.oldest_first { "Oldest first" } else { "Newest first" }, false).child(icon(I_SORT, 12.)).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            this.oldest_first = !this.oldest_first;
            cx.notify();
        }));
        out.push(
            div()
                .mt(px(22.))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(search_box)
                .child(div().flex_1().text_size(px(13.)).text_color(rgb(p().muted)).child(format!(
                    "{} dictation{}, {} words",
                    entries.len(),
                    if entries.len() == 1 { "" } else { "s" },
                    fmt_thousands(words)
                )))
                .child(sort)
                .into_any_element(),
        );
        if all_count > 0 {
            let mut chips = div().mt(px(10.)).flex().flex_wrap().items_center().gap(px(6.));
            chips = chips.child(self.chip("app-all", "All apps", self.app_filter.is_none(), cx.listener(|this, _: &ClickEvent, _, cx| {
                this.app_filter = None;
                cx.notify();
            })));
            for (i, (app, n)) in apps.iter().take(6).enumerate() {
                let a = app.clone();
                let on = self.app_filter.as_deref() == Some(app.as_str());
                chips = chips.child(self.chip(SharedString::from(format!("app-{i}")), &format!("{app}  {n}"), on, cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.app_filter = if this.app_filter.as_deref() == Some(a.as_str()) { None } else { Some(a.clone()) };
                    cx.notify();
                })));
            }
            chips = chips.child(div().w(px(14.)));
            for (id, label, f) in [("st-all", "Everything", StatusFilter::All), ("st-np", "Not pasted", StatusFilter::NotPasted), ("st-ns", "Not sent", StatusFilter::NotSent)] {
                chips = chips.child(self.chip(id, label, self.status_filter == f, cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.status_filter = f;
                    cx.notify();
                })));
            }
            out.push(chips.into_any_element());
        }

        if entries.is_empty() {
            let msg = if all_count > 0 || !query.is_empty() {
                "Nothing matches these filters.".to_string()
            } else {
                format!("Nothing yet. Press {shortcut} in any app, talk, and what you say shows up here.")
            };
            out.push(div().mt(px(40.)).text_size(px(14.)).text_color(rgb(p().muted)).child(msg).into_any_element());
            return out;
        }
        let mut last_day = None;
        for (i, e) in entries.iter().take(400).enumerate() {
            let d = e.local_time().date_naive();
            if last_day != Some(d) {
                out.push(section(store::day_label(d, today)).into_any_element());
                last_day = Some(d);
            }
            let row = self.history_row(e, cx);
            out.push(if i == 0 { div().relative().child(row).child(self.mark("history-first")).into_any_element() } else { row });
        }
        out
    }

    /// What needs the user: one InfoBar per problem, each with one action.
    fn needs_you(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (r, waiting, waiting_live) = {
            let v = self.voxa.read(cx);
            let waiting: Vec<u64> = v
                .history
                .entries
                .iter()
                .filter(|e| e.unsent() && !v.is_live(e.id) && e.audio.as_ref().is_some_and(|a| a.exists()))
                .map(|e| e.id)
                .collect();
            let waiting_live = v.history.entries.iter().filter(|e| matches!(e.status, Status::Waiting(_)) && v.is_live(e.id)).count();
            (v.readiness(), waiting, waiting_live)
        };
        let mut out: Vec<AnyElement> = Vec::new();
        if r.session == Session::Expired && !self.dismissed.contains(&"signin") {
            let body = if waiting_live > 0 {
                format!("Voxa can't write anything until you sign in. {waiting_live} dictation{} waiting and will be written out when you do.", if waiting_live == 1 { " is" } else { "s are" })
            } else {
                "Voxa can't write anything until you sign in.".into()
            };
            out.push(
                info_bar(
                    Bar::Error,
                    "You're signed out of ChatGPT.",
                    &body,
                    Some(wbtn("ib-signin", "Sign in", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.sign_in(cx)))).into_any_element()),
                    None,
                )
                .into_any_element(),
            );
        }
        match r.blocker() {
            Some(Blocker::MicDenied) | Some(Blocker::MicMissing) if !self.dismissed.contains(&"mic") => {
                let missing = r.blocker() == Some(Blocker::MicMissing);
                out.push(
                    info_bar(
                        Bar::Error,
                        if missing { "No microphone found." } else { "Voxa can't use the microphone." },
                        if missing { crate::os::MIC_MISSING_HINT } else { crate::os::MIC_DENIED_HINT },
                        Some(wbtn("ib-mic", "Open settings", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.open_mic_settings(cx)))).into_any_element()),
                        Some(self.close_btn("mic", cx)),
                    )
                    .into_any_element(),
                );
            }
            _ => {}
        }
        // Warn before a recording fails: under 500 MB free on the disk Voxa saves to.
        // Test only (with a separate VOXA_DATA folder): VOXA_TEST_DISK_FREE=<bytes> pretends the disk is that full.
        let test_free = std::env::var("VOXA_TEST_DISK_FREE").ok().and_then(|v| v.parse::<u64>().ok()).filter(|_| crate::test_hooks());
        if let Some(free) = test_free.or_else(|| crate::os::disk_free_bytes(&crate::data_dir())).filter(|f| *f < 500_000_000) {
            if !self.dismissed.contains(&"disk") {
                let ours = self.voxa.read(cx).history.audio_bytes() as f64 / 1e6;
                out.push(
                    info_bar(
                        Bar::Warning,
                        "Your disk is almost full.",
                        &format!("{:.0} MB left. Voxa needs space to save recordings; its own recordings use {ours:.0} MB.", free as f64 / 1e6),
                        Some(wbtn("ib-disk", "Free up space", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.go(Page::Settings, cx))).into_any_element()),
                        Some(self.close_btn("disk", cx)),
                    )
                    .into_any_element(),
                );
            }
        }
        if r.network == Network::Down && !self.dismissed.contains(&"offline") {
            out.push(info_bar(Bar::Warning, "You're offline.", "You can still dictate. Voxa keeps what you say and sends it when you're back.", None, Some(self.close_btn("offline", cx))).into_any_element());
        }
        if !waiting.is_empty() && r.session != Session::Expired && !self.dismissed.contains(&"waiting") {
            let n = waiting.len();
            out.push(
                info_bar(
                    Bar::Warning,
                    &format!("{n} dictation{} not written out yet.", if n == 1 { " was" } else { "s were" }),
                    "The recording is kept on this PC. Voxa can send it now; the text will be ready to copy.",
                    Some(wbtn("ib-send", "Send now", true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.resend_all(cx)))).into_any_element()),
                    Some(self.close_btn("waiting", cx)),
                )
                .into_any_element(),
            );
        }
        out.extend(self.update_bars(cx));

        out
    }

    /// Home bars from the updater (in context, never a toast; docs/notifications.md): Windows
    /// "Voxa was updated", macOS "Voxa X is out" and "needs Accessibility access again".
    fn update_bars(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let u = self.voxa.read(cx).update_view().clone();
        let mut out = Vec::new();
        let close = |cx: &mut Context<Self>| {
            div()
                .id("close-update")
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|s| s.bg(rgba(p().hover_a)))
                .text_color(rgb(p().muted))
                .child(icon(I_CLOSE, 10.))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.update_command(Command::DismissUpdateNote, cx))))
                .into_any_element()
        };
        if let Some(to) = &u.updated_to {
            out.push(
                info_bar(
                    Bar::Info,
                    &format!("Voxa was updated to {to}."),
                    "Your history, settings and shortcut are as you left them.",
                    Some(wbtn("ib-whats-new", "What's new", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.update_command(Command::OpenReleaseNotes, cx)))).into_any_element()),
                    Some(close(cx)),
                )
                .into_any_element(),
            );
        }
        if let Some(v) = &u.mac_available {
            let url = u.download_url.clone().unwrap_or_default();
            out.push(
                info_bar(
                    Bar::Info,
                    &format!("Voxa {v} is out."),
                    "To update, download it, quit Voxa, then drag the new Voxa into Applications and choose Replace. Your history and settings stay. The first time you open it, macOS may say it can't check Voxa. Go to System Settings, Privacy and Security, and choose Open Anyway. macOS may ask again for microphone and Accessibility access.",
                    Some(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(wbtn("ib-mac-download", format!("Download Voxa {v}"), true).on_click(move |_, _, _| {
                                if url.starts_with("https://github.com/blackscythe123/voxa/releases/download/") {
                                    crate::os::open(std::ffi::OsStr::new(&url));
                                }
                            }))
                            .child(wbtn("ib-mac-how", "How to update", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.update_command(Command::OpenReleaseNotes, cx)))))
                            .into_any_element(),
                    ),
                    Some(close(cx)),
                )
                .into_any_element(),
            );
        }
        if u.mac_accessibility_again {
            out.push(
                info_bar(
                    Bar::Warning,
                    crate::update::ACCESS_TITLE,
                    &crate::update::access_body(crate::os::paste_access_page()),
                    Some(wbtn("ib-access", "Open settings", true).on_click(|_, _, _| open_accessibility()).into_any_element()),
                    None,
                )
                .into_any_element(),
            );
        }
        out
    }

    fn chip(&self, id: impl Into<gpui::ElementId>, label: &str, on: bool, f: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static) -> AnyElement {
        div()
            .id(id.into())
            .h(px(28.))
            .px(px(12.))
            .flex()
            .items_center()
            .rounded(px(14.))
            .text_size(px(13.))
            .cursor_pointer()
            .border_1()
            .when(on, |d| d.bg(rgb(p().accent)).text_color(rgb(p().on_accent)).border_color(rgb(p().accent)))
            .when(!on, |d| d.bg(rgb(p().card)).border_color(rgba(p().line_a)).hover(|s| s.bg(rgb(p().hover))))
            .child(label.to_string())
            .on_click(f)
            .into_any_element()
    }

    fn icon_btn(&self, id: String, glyph: char, tip: &'static str, danger: bool, f: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static) -> AnyElement {
        div()
            .id(SharedString::from(id))
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .cursor_pointer()
            .text_color(rgb(if danger { p().danger_text } else { p().body }))
            .hover(|s| s.bg(rgba(p().hover_a)))
            .tooltip(move |_, cx| cx.new(|_| Tip(tip)).into())
            .child(icon(glyph, 13.))
            .on_click(f)
            .into_any_element()
    }

    fn close_btn(&self, key: &'static str, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id(SharedString::from(format!("close-{key}")))
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .cursor_pointer()
            .hover(|s| s.bg(rgba(p().hover_a)))
            .text_color(rgb(p().muted))
            .child(icon(I_CLOSE, 10.))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.dismissed.push(key);
                cx.notify();
            }))
            .into_any_element()
    }

    fn history_row(&self, e: &store::Entry, cx: &mut Context<Self>) -> AnyElement {
        let id = e.id;
        let live = self.voxa.read(cx).is_live(id);
        let has_audio = e.audio.as_ref().is_some_and(|a| a.exists());
        let (body, muted) = match &e.status {
            Status::Pasted | Status::Ready => (e.text.clone(), false),
            Status::Waiting(why) | Status::Failed(why) => (format!("{} of speech. {why}.", secs_label(e.secs)), true),
        };
        let note = match &e.status {
            Status::Ready => Some(("Not pasted", crate::os::NOT_PASTED_NOTE)),
            Status::Failed(_) => Some(("Not sent", "")),
            Status::Waiting(_) => Some(("Waiting", "")),
            Status::Pasted => None,
        };
        let mut actions = div().flex().items_center().gap(px(2.)).flex_none();
        if matches!(e.status, Status::Pasted | Status::Ready) {
            let copied = self.copied == Some(id);
            let text = e.text.clone();
            actions = actions.child(
                wbtn(SharedString::from(format!("copy-{id}")), if copied { "Copied" } else { "Copy" }, false)
                    .h(px(28.))
                    .text_size(px(13.))
                    .mr(px(6.))
                    .child(icon(if copied { I_CHECK } else { I_COPY }, 12.))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        this.copied = Some(id);
                        cx.notify();
                    })),
            );
        }
        if has_audio {
            let playing = self.playing == Some(id);
            actions = actions.child(self.icon_btn(format!("play-{id}"), if playing { I_STOP } else { I_PLAY }, if playing { "Stop" } else { "Play the recording" }, false, cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_play(id, cx))));
            let unsent = matches!(e.status, Status::Waiting(_) | Status::Failed(_));
            let in_flight = live && matches!(&e.status, Status::Waiting(w) if w == store::RECORDING || w == store::WRITING);
            if (!live || unsent) && !in_flight {
                let (glyph, tip) = if unsent { (I_SEND, "Send it now") } else { (I_RETRY, "Write it out again") };
                actions = actions.child(self.icon_btn(format!("retry-{id}"), glyph, tip, false, cx.listener(move |this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.resend(id, cx)))));
            }
            actions = actions.child(self.icon_btn(format!("folder-{id}"), I_FOLDER, "Show the recording in its folder", false, cx.listener(move |this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, _| v.show_in_folder(id)))));
        }
        if !live {
            if self.confirm_entry == Some(id) {
                actions = actions.child(
                    wbtn(SharedString::from(format!("del-yes-{id}")), "Delete", true)
                        .h(px(28.))
                        .text_size(px(13.))
                        .bg(rgb(p().danger))
                        .text_color(rgb(p().on_danger))
                        .hover(|s| s.bg(rgb(p().danger_hover)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.confirm_entry = None;
                            if this.playing == Some(id) {
                                this.playing = None;
                                crate::os::stop_audio();
                            }
                            this.voxa.update(cx, |v, cx| v.delete_entry(id, cx));
                        })),
                );
            } else {
                actions = actions.child(self.icon_btn(format!("del-{id}"), I_DELETE, "Delete this dictation and its recording", false, cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.confirm_entry = Some(id);
                    cx.notify();
                })));
            }
        }
        let note_color = match &e.status {
            Status::Failed(_) => p().error,
            _ => p().warn_text,
        };
        div()
            .flex()
            .items_start()
            .gap(px(14.))
            .px(px(14.))
            .py(px(12.))
            .mb(px(3.))
            .bg(rgb(p().card))
            .border_1()
            .border_color(rgba(p().card_border_a))
            .rounded(px(4.))
            .child(app_badge_via(&e.app, e.via.as_deref(), 28.).mt(px(2.)))
            .child(
                div()
                    .w(px(110.))
                    .flex_none()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(rgb(p().muted))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(p().text)).child(time_label(e)))
                    .child(e.app.clone())
                    .children({
                        // One line: "in Brave, from Gmail".
                        let from = e.started_in.as_ref().filter(|s| **s != e.app);
                        let line = match (e.via.as_ref(), from) {
                            (Some(b), Some(f)) => Some(format!("in {b}, from {f}")),
                            (Some(b), None) => Some(format!("in {b}")),
                            (None, Some(f)) => Some(format!("from {f}")),
                            _ => None,
                        };
                        line.map(|l| div().child(l))
                    })
                    .children(note.map(|(n, _)| div().text_color(rgb(note_color)).child(n))),
            )
            .child(
                div()
                    .id(SharedString::from(format!("open-{id}")))
                    .flex_1()
                    .min_w(px(0.))
                    .text_size(px(14.))
                    .line_height(px(21.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go(Page::Detail(id), cx)))
                    .child(div().text_color(rgb(if muted { p().muted } else { p().text })).hover(|s| s.text_color(rgb(p().accent))).child(body))
                    .children(note.filter(|(_, why)| !why.is_empty()).map(|(_, why)| div().mt(px(4.)).text_size(px(12.)).line_height(px(16.)).text_color(rgb(p().muted)).child(why))),
            )
            .child(actions)
            .into_any_element()
    }

    fn detail(&mut self, id: u64, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(e) = self.voxa.read(cx).history.get(id).cloned() else {
            return vec![
                div().text_size(px(14.)).text_color(rgb(p().muted)).child("This dictation was deleted.").into_any_element(),
                wbtn("back-gone", "Back to History", false).mt(px(12.)).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.go(Page::History, cx))).into_any_element(),
            ];
        };
        let live = self.voxa.read(cx).is_live(id);
        let has_audio = e.audio.as_ref().is_some_and(|a| a.exists());
        let when = e.local_time();
        let mut out: Vec<AnyElement> = vec![
            div()
                .id("back")
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(13.))
                .text_color(rgb(p().accent))
                .cursor_pointer()
                .child(icon(I_BACK, 12.))
                .child("History")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.go(Page::History, cx)))
                .into_any_element(),
        ];
        // Where and when.
        let place = match (e.via.as_ref(), e.started_in.as_ref().filter(|s| **s != e.app)) {
            (Some(b), Some(f)) => format!("in {b}, started in {f}"),
            (Some(b), None) => format!("in {b}"),
            (None, Some(f)) => format!("started in {f}"),
            _ => String::new(),
        };
        let status = match &e.status {
            Status::Pasted => crate::os::DONE_LABEL.to_string(),
            Status::Ready => "Not pasted".to_string(),
            Status::Waiting(w) => w.clone(),
            Status::Failed(f) => f.clone(),
        };
        out.push(
            div()
                .mt(px(14.))
                .flex()
                .items_center()
                .gap(px(14.))
                .child(app_badge_via(&e.app, e.via.as_deref(), 44.))
                .child(
                    div()
                        .child(div().text_size(px(24.)).line_height(px(30.)).font_weight(FontWeight::SEMIBOLD).child(e.app.clone()))
                        .child(div().text_size(px(13.)).text_color(rgb(p().muted)).child(
                            [when.format("%A %-d %B %Y, %H:%M").to_string(), secs_label(e.secs), format!("{} words", e.words()), status, place]
                                .into_iter()
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                                .join("  ·  "),
                        )),
                )
                .into_any_element(),
        );

        // The text: read, copy, or correct it.
        let editing = self.editing == Some(id);
        let text_card = if editing {
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_size(px(12.)).text_color(rgb(p().muted)).child("Correct the text. Voxa keeps the recording either way."))
                .child(self.edit_box.clone())
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .justify_end()
                        .child(wbtn("edit-cancel", "Cancel", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.editing = None;
                            cx.notify();
                        })))
                        .child(wbtn("edit-save", "Save", true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let new = this.edit_box.read(cx).text();
                            let old = this.voxa.read(cx).history.get(id).map(|e| e.text.clone()).unwrap_or_default();
                            this.editing = None;
                            if new.trim() != old.trim() && !new.trim().is_empty() {
                                this.suggestion = voxa_core::text::changed_phrase(&old, &new);
                                this.voxa.update(cx, |v, cx| v.edit_entry(id, new, cx));
                            }
                            cx.notify();
                        }))),
                )
        } else {
            let copied = self.copied == Some(id);
            let text = e.text.clone();
            let can_edit = matches!(e.status, Status::Pasted | Status::Ready);
            div()
                .child(div().text_size(px(16.)).line_height(px(26.)).child(if e.text.is_empty() { "No text yet.".to_string() } else { e.text.clone() }))
                .child(
                    div()
                        .mt(px(14.))
                        .flex()
                        .gap(px(8.))
                        .when(can_edit, |d| {
                            d.child(
                                wbtn("copy-detail", if copied { "Copied" } else { "Copy" }, false).child(icon(if copied { I_CHECK } else { I_COPY }, 12.)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                                    this.copied = Some(id);
                                    cx.notify();
                                })),
                            )
                            .child(wbtn("edit", "Edit", false).child(icon(I_EDIT, 12.)).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                let t = this.voxa.read(cx).history.get(id).map(|e| e.text.clone()).unwrap_or_default();
                                this.edit_box.update(cx, |b, cx| b.set_text(&t, cx));
                                this.edit_box.read(cx).focus(window);
                                this.editing = Some(id);
                                this.suggestion = None;
                                cx.notify();
                            })))
                        }),
                )
        };
        out.push(card().mt(px(18.)).flex_col().items_start().py(px(18.)).child(text_card.w_full()).into_any_element());

        if let Some((from, to)) = self.suggestion.clone() {
            let (f2, t2) = (from.clone(), to.clone());
            out.push(
                div()
                    .mt(px(8.))
                    .px(px(16.))
                    .py(px(12.))
                    .rounded(px(4.))
                    .bg(rgb(p().accent_wash))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(icon(I_WORDS, 14.).text_color(rgb(p().accent)))
                    .child(div().flex_1().text_size(px(14.)).child(format!("Always change \"{from}\" to \"{to}\" in future dictations?")))
                    .child(wbtn("sug-no", "No thanks", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.suggestion = None;
                        cx.notify();
                    })))
                    .child(wbtn("sug-yes", "Add to Words", true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let (f, t) = (f2.clone(), t2.clone());
                        this.voxa.update(cx, |v, cx| v.update_words(|w| w.fixes.push(store::Pair { from: f, to: t }), cx));
                        this.suggestion = None;
                        cx.notify();
                    })))
                    .into_any_element(),
            );
        }

        // The recording.
        if has_audio {
            let playing = self.playing == Some(id);
            let progress = match (playing, self.play_started) {
                (true, Some((t, len))) if len > 0.0 => (t.elapsed().as_secs_f32() / len).clamp(0.0, 1.0),
                _ => 0.0,
            };
            let file = e.audio.clone().unwrap_or_default();
            out.push(section("Recording").into_any_element());
            out.push(
                card()
                    .child(self.icon_btn(format!("dplay-{id}"), if playing { I_STOP } else { I_PLAY }, if playing { "Stop" } else { "Play" }, false, cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_play(id, cx))))
                    .child(div().flex_1().h(px(4.)).rounded(px(2.)).bg(rgb(p().track)).child(div().h_full().w(gpui::relative(progress)).rounded(px(2.)).bg(rgb(p().accent))))
                    .child(div().w(px(60.)).flex().justify_end().text_size(px(13.)).text_color(rgb(p().muted)).child(secs_label(e.secs)))
                    .child(self.icon_btn(format!("dfolder-{id}"), I_FOLDER, "Show the file", false, cx.listener(move |_, _: &ClickEvent, _, _| crate::os::reveal(&file))))
                    .into_any_element(),
            );
        }

        // What else can be done with it.
        let unsent = matches!(e.status, Status::Waiting(_) | Status::Failed(_));
        let in_flight = live && matches!(&e.status, Status::Waiting(w) if w == store::RECORDING || w == store::WRITING);
        let mut actions = div().mt(px(18.)).flex().gap(px(8.));
        if has_audio && (!live || unsent) && !in_flight {
            actions = actions.child(
                wbtn("dretry", if unsent { "Send now" } else { "Write it out again" }, false)
                    .child(icon(if unsent { I_SEND } else { I_RETRY }, 12.))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.resend(id, cx)))),
            );
        }
        if !live {
            actions = actions.child(if self.confirm_entry == Some(id) {
                wbtn("ddel-yes", "Delete it and its recording", true).bg(rgb(p().danger)).text_color(rgb(p().on_danger)).hover(|s| s.bg(rgb(p().danger_hover))).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.confirm_entry = None;
                    if this.playing == Some(id) {
                        this.playing = None;
                        crate::os::stop_audio();
                    }
                    this.voxa.update(cx, |v, cx| v.delete_entry(id, cx));
                    this.go(Page::History, cx);
                }))
            } else {
                wbtn("ddel", "Delete", false).child(icon(I_DELETE, 12.)).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.confirm_entry = Some(id);
                    cx.notify();
                }))
            });
        }
        out.push(actions.into_any_element());
        out
    }

    fn words_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let w = self.voxa.read(cx).words();
        let apps: Vec<String> = {
            let v = self.voxa.read(cx);
            let mut counts: Vec<(String, usize)> = Vec::new();
            for e in v.history.entries.iter().rev().take(2000) {
                if e.app == crate::import::UNKNOWN_APP {
                    continue;
                }
                match counts.iter_mut().find(|(a, _)| *a == e.app) {
                    Some((_, n)) => *n += 1,
                    None => counts.push((e.app.clone(), 1)),
                }
            }
            counts.sort_by(|a, b| b.1.cmp(&a.1));
            counts.into_iter().map(|(a, _)| a).filter(|a| !w.rules.iter().any(|r| r.app == *a)).take(8).collect()
        };
        let mut out: Vec<AnyElement> = vec![
            div().text_size(px(28.)).line_height(px(36.)).font_weight(FontWeight::SEMIBOLD).child("Words").into_any_element(),
            div()
                .mt(px(4.))
                .text_size(px(14.))
                .text_color(rgb(p().muted))
                .child("Fix what ChatGPT keeps getting wrong, and expand things you say often. Applied on this PC after every dictation, before it is pasted.")
                .into_any_element(),
        ];
        // words.json couldn't be read (locked or damaged): the change wasn't saved, the list is kept.
        if let Some(e) = self.voxa.read(cx).words_error.clone() {
            out.push(info_bar(Bar::Error, "Words not saved", &e, None, None).mt(px(12.)).into_any_element());
        }

        // Fixes and snippets share a shape: a pair list with an add row.
        let pair_list = |this: &mut Self, title: &str, sub: &str, key: &'static str, items: Vec<store::Pair>, from: Entity<TextInput>, to: Entity<TextInput>, cx: &mut Context<Self>| -> Vec<AnyElement> {
            let mut v: Vec<AnyElement> = vec![section(title.to_string()).into_any_element(), div().mt(px(-4.)).mb(px(8.)).text_size(px(12.)).text_color(rgb(p().muted)).child(sub.to_string()).into_any_element()];
            let (f, t) = (from.clone(), to.clone());
            v.push(
                card()
                    .mb(px(3.))
                    .child(div().flex_1().child(from))
                    .child(icon(I_ARROW, 12.).text_color(rgb(p().muted)))
                    .child(div().flex_1().child(to))
                    .child(wbtn(SharedString::from(format!("{key}-add")), "Add", true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let (a, b) = (f.read(cx).text(), t.read(cx).text());
                        if a.trim().is_empty() || b.trim().is_empty() {
                            return;
                        }
                        let pair = store::Pair { from: a.trim().to_string(), to: b.trim().to_string() };
                        this.voxa.update(cx, |v, cx| {
                            v.update_words(|w| if key == "fix" { w.fixes.push(pair) } else { w.snippets.push(pair) }, cx)
                        });
                        f.update(cx, |i, cx| i.set_text("", cx));
                        t.update(cx, |i, cx| i.set_text("", cx));
                    })))
                    .into_any_element(),
            );
            for (i, p) in items.iter().enumerate() {
                v.push(
                    card()
                        .min_h(px(48.))
                        .py(px(8.))
                        .mb(px(3.))
                        .child(div().flex_1().min_w(px(0.)).text_size(px(14.)).text_color(rgb(crate::theme::p().muted)).child(p.from.clone()))
                        .child(icon(I_ARROW, 12.).text_color(rgb(crate::theme::p().muted)))
                        .child(div().flex_1().min_w(px(0.)).text_size(px(14.)).child(p.to.clone()))
                        .child(this.icon_btn(format!("{key}-del-{i}"), I_DELETE, "Remove", false, cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.voxa.update(cx, |v, cx| {
                                v.update_words(|w| {
                                    let list = if key == "fix" { &mut w.fixes } else { &mut w.snippets };
                                    if i < list.len() {
                                        list.remove(i);
                                    }
                                }, cx)
                            })
                        })))
                        .into_any_element(),
                );
            }
            v
        };
        let (ff, ft, sf, st) = (self.fix_from.clone(), self.fix_to.clone(), self.snip_from.clone(), self.snip_to.clone());
        out.extend(pair_list(self, "Fixes", "Names and words ChatGPT spells wrong. Tip: edit a dictation and Voxa offers to add the fix for you.", "fix", w.fixes.clone(), ff, ft, cx));
        out.extend(pair_list(self, "Snippets", "Say a short phrase, get the full text: an email address, a sign-off, a link.", "snip", w.snippets.clone(), sf, st, cx));

        out.push(section("Spoken formatting").into_any_element());
        out.push(
            card()
                .child(icon(I_TEXT, 18.).w(px(20.)))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .child(div().text_size(px(14.)).child("Say \"new line\", \"new paragraph\" or \"bullet point\""))
                        .child(div().text_size(px(12.)).text_color(rgb(p().muted)).child("Turns them into line breaks and bullets. In chats and terminals a line break may send the message.")),
                )
                .child(toggle("spoken-fmt", w.spoken_formatting).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.update_words(|w| w.spoken_formatting = !w.spoken_formatting, cx)))))
                .into_any_element(),
        );

        out.push(section("Per-app rules").into_any_element());
        out.push(div().mt(px(-4.)).mb(px(8.)).text_size(px(12.)).text_color(rgb(p().muted)).child("How text should look in a particular app or site.").into_any_element());
        for (i, r) in w.rules.iter().enumerate() {
            let (np, lc) = (r.no_final_period, r.lowercase);
            out.push(
                card()
                    .mb(px(3.))
                    .child(app_badge(&r.app, 28.))
                    .child(div().w(px(160.)).text_size(px(14.)).child(r.app.clone()))
                    .child(div().flex_1().flex().gap(px(18.)).text_size(px(13.)).child(div().flex().items_center().gap(px(8.)).child("No full stop at the end").child(toggle(Box::leak(format!("rule-np-{i}").into_boxed_str()), np).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.voxa.update(cx, |v, cx| v.update_words(|w| if let Some(r) = w.rules.get_mut(i) { r.no_final_period = !np }, cx))
                    })))).child(div().flex().items_center().gap(px(8.)).child("lowercase").child(toggle(Box::leak(format!("rule-lc-{i}").into_boxed_str()), lc).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.voxa.update(cx, |v, cx| v.update_words(|w| if let Some(r) = w.rules.get_mut(i) { r.lowercase = !lc }, cx))
                    })))))
                    .child(self.icon_btn(format!("rule-del-{i}"), I_DELETE, "Remove", false, cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.voxa.update(cx, |v, cx| v.update_words(|w| if i < w.rules.len() { w.rules.remove(i); }, cx))
                    })))
                    .into_any_element(),
            );
        }
        if !apps.is_empty() {
            let mut chips = div().mt(px(6.)).flex().flex_wrap().items_center().gap(px(6.)).child(div().text_size(px(13.)).text_color(rgb(p().muted)).mr(px(4.)).child("Add a rule for"));
            for (i, a) in apps.into_iter().enumerate() {
                let app = a.clone();
                chips = chips.child(self.chip(SharedString::from(format!("rule-add-{i}")), &a, false, cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let app = app.clone();
                    this.voxa.update(cx, |v, cx| v.update_words(|w| w.rules.push(store::AppRule { app, no_final_period: true, lowercase: false }), cx))
                })));
            }
            out.push(chips.into_any_element());
        }
        out.push(div().h(px(30.)).into_any_element());
        out
    }

    fn toggle_play(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.playing == Some(id) {
            crate::os::stop_audio();
            self.playing = None;
            cx.notify();
            return;
        }
        let secs = self.voxa.read(cx).play_entry(id);
        if let Some(secs) = secs {
            self.playing = Some(id);
            self.play_started = Some((std::time::Instant::now(), secs));
            // Redraw the progress bar while it plays.
            cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                let go_on = this.update(cx, |h, cx| {
                    cx.notify();
                    h.playing == Some(id)
                });
                if !matches!(go_on, Ok(true)) {
                    break;
                }
            })
            .detach();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs_f32(secs + 0.3)).await;
                let _ = this.update(cx, |h, cx| {
                    if h.playing == Some(id) {
                        h.playing = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn range_dates(&self, entries: &[store::Entry]) -> (chrono::NaiveDate, chrono::NaiveDate) {
        use chrono::Datelike;
        let today = chrono::Local::now().date_naive();
        let days = |n: i64| today - chrono::Duration::days(n - 1);
        match self.range {
            Range::Days7 => (days(7), today),
            Range::Days30 => (days(30), today),
            Range::ThisMonth => (today.with_day(1).unwrap(), today),
            Range::Days90 => (days(90), today),
            Range::ThisYear => (chrono::NaiveDate::from_ymd_opt(today.year(), 1, 1).unwrap(), today),
            Range::All => (entries.first().map(|e| e.local_time().date_naive()).unwrap_or(today).min(today), today),
            Range::Custom => self.custom,
        }
    }

    fn stat_card(n: String, l: &str) -> gpui::Div {
        div()
            .flex_1()
            .min_w(px(0.))
            .px(px(18.))
            .py(px(16.))
            .bg(rgb(p().card))
            .border_1()
            .border_color(rgba(p().card_border_a))
            .rounded(px(4.))
            .child(div().text_size(px(30.)).line_height(px(38.)).font_weight(FontWeight::SEMIBOLD).child(n))
            .child(div().text_size(px(13.)).text_color(rgb(p().muted)).child(l.to_string()))
    }

    fn insights(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let entries = self.voxa.read(cx).history.entries.clone();
        let (from, to) = self.range_dates(&entries);
        let today = chrono::Local::now().date_naive();
        let st = store::stats(&entries, from, to, today);
        let label = if chrono::Datelike::year(&from) == chrono::Datelike::year(&to) { format!("{} to {}", from.format("%-d %B"), to.format("%-d %B %Y")) } else { format!("{} to {}", from.format("%-d %B %Y"), to.format("%-d %B %Y")) };
        let dur = |m: u32| if m >= 60 { format!("{}h {}m", m / 60, m % 60) } else { format!("{m} min") };

        let mut out: Vec<AnyElement> = vec![
            div()
                .flex()
                .items_end()
                .justify_between()
                .child(div().child(div().text_size(px(28.)).line_height(px(36.)).font_weight(FontWeight::SEMIBOLD).child("Insights")).child(div().mt(px(2.)).text_size(px(14.)).text_color(rgb(p().muted)).child(label)))
                .into_any_element(),
        ];
        // Range picker.
        let mut chips = div().mt(px(14.)).flex().flex_wrap().items_center().gap(px(6.));
        for (r, name) in Range::ALL {
            chips = chips.child(self.chip(SharedString::from(format!("range-{name}")), name, self.range == r, cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.range = r;
                this.chart_pick = None;
                cx.notify();
            })));
        }
        out.push(chips.into_any_element());
        if self.range == Range::Custom {
            let stepper = |id: &'static str, which: usize, d: chrono::NaiveDate, cx: &mut Context<Self>| {
                let step = move |delta: i64| {
                    move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                        let t = chrono::Local::now().date_naive();
                        let (mut a, mut b) = this.custom;
                        if which == 0 { a = (a + chrono::Duration::days(delta)).min(b) } else { b = (b + chrono::Duration::days(delta)).max(a).min(t) }
                        this.custom = (a, b);
                        cx.notify();
                    }
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(self.icon_btn(format!("{id}-m30"), I_PREV_MONTH, "30 days earlier", false, cx.listener(step(-30))))
                    .child(self.icon_btn(format!("{id}-m1"), I_PREV, "A day earlier", false, cx.listener(step(-1))))
                    .child(div().w(px(120.)).flex().justify_center().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(d.format("%-d %b %Y").to_string()))
                    .child(self.icon_btn(format!("{id}-p1"), I_NEXT, "A day later", false, cx.listener(step(1))))
                    .child(self.icon_btn(format!("{id}-p30"), I_NEXT_MONTH, "30 days later", false, cx.listener(step(30))))
            };
            let (a, b) = self.custom;
            out.push(
                div()
                    .mt(px(10.))
                    .px(px(14.))
                    .py(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .bg(rgb(p().card))
                    .border_1()
                    .border_color(rgba(p().card_border_a))
                    .rounded(px(4.))
                    .text_size(px(13.))
                    .child("From")
                    .child(stepper("from", 0, a, cx))
                    .child("to")
                    .child(stepper("to", 1, b, cx))
                    .into_any_element(),
            );
        }
        out.push(
            div()
                .mt(px(16.))
                .flex()
                .gap(px(3.))
                .child(Self::stat_card(fmt_thousands(st.words), "words"))
                .child(Self::stat_card(fmt_thousands(st.dictations), "dictations"))
                .child(Self::stat_card(dur(st.minutes_saved), "faster than typing"))
                .into_any_element(),
        );
        out.push(
            div()
                .mt(px(3.))
                .flex()
                .gap(px(3.))
                .child(Self::stat_card(dur((st.secs_spoken / 60.0).round() as u32), "spent talking"))
                .child(Self::stat_card(if st.wpm > 0 { format!("{} wpm", st.wpm) } else { "-".into() }, "speaking speed"))
                .child(Self::stat_card(format!("{} day{}", st.streak_days, if st.streak_days == 1 { "" } else { "s" }), "in a row, up to today"))
                .into_any_element(),
        );

        // Chart: a real scale, a tooltip per bar, click a bar for that period's details.
        let metric = self.chart_metric;
        let n = st.buckets.len().max(1);
        let max = st.buckets.iter().map(|b| metric.of(b)).fold(0.0f32, f32::max);
        let ticks = store::nice_ticks(max);
        let top = ticks.last().copied().unwrap_or(1.0).max(1.0);
        let plot_h = 190.0;
        let every = n.div_ceil(12);
        let unit_word = match (n == (to - from).num_days() as usize + 1, st.buckets.first().map(|b| b.from != b.to && b.to.signed_duration_since(b.from).num_days() > 7)) {
            (true, _) => "day",
            (false, Some(true)) => "month",
            _ => "week",
        };
        let title = match metric {
            Metric::Words => format!("Words per {unit_word}"),
            Metric::Dictations => format!("Dictations per {unit_word}"),
            Metric::Minutes => format!("Minutes talking per {unit_word}"),
        };
        let pick = self.chart_pick.filter(|i| *i < st.buckets.len());
        let mut metric_chips = div().flex().gap(px(6.));
        for (id, label, m) in [("m-words", "Words", Metric::Words), ("m-dict", "Dictations", Metric::Dictations), ("m-min", "Minutes", Metric::Minutes)] {
            metric_chips = metric_chips.child(self.chip(id, label, metric == m, cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.chart_metric = m;
                cx.notify();
            })));
        }
        // Y axis labels and hairline gridlines at the same heights.
        let y_of = |v: f32| plot_h - plot_h * (v / top);
        let axis = div().relative().w(px(52.)).flex_none().h(px(plot_h)).children(ticks.iter().map(|t| {
            div().absolute().right(px(8.)).top(px(y_of(*t) - 8.)).text_size(px(11.)).text_color(rgb(p().muted)).child(metric.tick(*t))
        }));
        let grid = div().absolute().top_0().left_0().size_full().children(ticks.iter().map(|t| {
            div().absolute().left_0().right_0().top(px(y_of(*t))).h(px(1.)).bg(rgb(if *t == 0.0 { p().grid_zero } else { p().grid }))
        }));
        let bars = div().absolute().top_0().left_0().size_full().flex().children(st.buckets.iter().enumerate().map(|(i, b)| {
            let v = metric.of(b);
            let h = if v > 0.0 { (plot_h * v / top).max(3.0) } else { 0.0 };
            let emphasised = match pick { Some(p) => p == i, None => b.current };
            let tip = (metric.value(b), b.period.clone(), match metric {
                Metric::Words => format!("{} dictations, {}", fmt_thousands(b.dictations), talk_time(b.secs)),
                Metric::Dictations => format!("{} words, {}", fmt_thousands(b.words), talk_time(b.secs)),
                Metric::Minutes => format!("{} words, {} dictations", fmt_thousands(b.words), fmt_thousands(b.dictations)),
            });
            // The whole column is the hover and click target, not just the painted bar.
            div()
                .id(SharedString::from(format!("bar-{i}")))
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_end()
                .cursor_pointer()
                .rounded(px(4.))
                .hover(|s| s.bg(rgba(p().accent_hover_a)))
                .tooltip(move |_, cx| cx.new(|_| BarTip { value: tip.0.clone(), period: tip.1.clone(), extra: tip.2.clone() }).into())
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.chart_pick = if this.chart_pick == Some(i) { None } else { Some(i) };
                    cx.notify();
                }))
                .child(div().w(gpui::relative(0.62)).max_w(px(24.)).h(px(h)).rounded_t(px(4.)).bg(rgb(if emphasised { p().accent } else { p().bar })))
        }));
        let labels = div().flex().pl(px(52.)).mt(px(8.)).children(st.buckets.iter().enumerate().map(|(i, b)| {
            let strong = pick == Some(i) || (pick.is_none() && b.current);
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .justify_center()
                .text_size(px(11.))
                .text_color(rgb(if strong { p().text } else { p().muted }))
                .when(strong, |x| x.font_weight(FontWeight::SEMIBOLD))
                .child(if i % every == 0 || strong { b.label.clone() } else { String::new() })
        }));
        out.push(
            div()
                .mt(px(3.))
                .px(px(20.))
                .py(px(18.))
                .bg(rgb(p().card))
                .border_1()
                .border_color(rgba(p().card_border_a))
                .rounded(px(4.))
                .child(
                    div()
                        .mb(px(18.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(metric_chips),
                )
                .child(div().flex().child(axis).child(div().relative().flex_1().min_w(px(0.)).h(px(plot_h)).child(grid).child(bars)))
                .child(labels)
                .child(div().mt(px(10.)).text_size(px(12.)).text_color(rgb(p().muted)).child("Point at a bar for its numbers; click it for the details."))
                .into_any_element(),
        );

        // The clicked bar's period, in full.
        if let Some(b) = pick.and_then(|i| st.buckets.get(i)).cloned() {
            let sub = store::stats(&entries, b.from, b.to, today);
            let apps = sub.per_app.iter().take(4).map(|(a, w)| format!("{a} ({})", fmt_thousands(*w))).collect::<Vec<_>>().join(", ");
            out.push(
                div()
                    .mt(px(3.))
                    .px(px(20.))
                    .py(px(16.))
                    .bg(rgb(p().card))
                    .border_1()
                    .border_l_4()
                    .border_color(rgba(p().card_border_a))
                    .border_color(rgb(p().accent))
                    .rounded(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(b.period.clone()))
                            .child(div().id("pick-clear").text_size(px(13.)).text_color(rgb(p().muted)).cursor_pointer().hover(|s| s.text_color(rgb(p().accent))).child("Clear").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.chart_pick = None;
                                cx.notify();
                            }))),
                    )
                    .child(
                        div()
                            .mt(px(10.))
                            .flex()
                            .gap(px(28.))
                            .children([
                                (fmt_thousands(sub.words), "words"),
                                (fmt_thousands(sub.dictations), "dictations"),
                                (talk_time(sub.secs_spoken).replace(" talking", ""), "talking"),
                                (if sub.wpm > 0 { format!("{}", sub.wpm) } else { "-".into() }, "words a minute"),
                            ]
                            .into_iter()
                            .map(|(n, l)| div().child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(n)).child(div().text_size(px(12.)).text_color(rgb(p().muted)).child(l)))),
                    )
                    .when(!apps.is_empty(), |d| d.child(div().mt(px(10.)).text_size(px(13.)).text_color(rgb(p().body)).child(format!("Where: {apps}"))))
                    .into_any_element(),
            );
        }

        // Highlights.
        let mut facts: Vec<String> = Vec::new();
        if let Some((d, w)) = &st.busiest_day {
            facts.push(format!("Busiest day: {d}, {} words", fmt_thousands(*w)));
        }
        if st.dictations > 0 {
            facts.push(format!("Average dictation: {} words. Longest: {} words.", st.avg_words, fmt_thousands(st.longest_words)));
        }
        if !facts.is_empty() {
            out.push(div().mt(px(10.)).flex().flex_col().gap(px(4.)).text_size(px(13.)).text_color(rgb(p().body)).children(facts).into_any_element());
        }

        if !st.per_app.is_empty() {
            out.push(section("Where you dictate").into_any_element());
            let top = st.per_app.first().map(|a| a.1).unwrap_or(1).max(1) as f32;
            for (app, words) in st.per_app.iter().take(10) {
                let share = *words as f32 / top;
                out.push(
                    card()
                        .min_h(px(52.))
                        .py(px(10.))
                        .mb(px(3.))
                        .child(app_badge(app, 28.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .child(div().text_size(px(14.)).child(app.clone()))
                                .child(div().mt(px(5.)).h(px(4.)).rounded(px(2.)).bg(rgb(p().track)).child(div().h_full().w(gpui::relative(share)).rounded(px(2.)).bg(rgb(p().accent)))),
                        )
                        .child(div().w(px(110.)).flex().justify_end().text_size(px(14.)).text_color(rgb(p().muted)).child(format!("{} words", fmt_thousands(*words))))
                        .into_any_element(),
                );
            }
        } else {
            out.push(div().mt(px(30.)).text_size(px(14.)).text_color(rgb(p().muted)).child("No dictations in this range.").into_any_element());
        }
        out.push(div().mt(px(16.)).mb(px(24.)).text_size(px(12.)).text_color(rgb(p().muted)).child(format!("\"Faster than typing\" compares your speaking time with typing the same words at {} words a minute.", store::TYPING_WPM as u32)).into_any_element());
        out
    }

    fn home(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (entries, shortcut) = {
            let v = self.voxa.read(cx);
            (v.history.entries.clone(), v.settings.hotkey.clone())
        };
        let today = chrono::Local::now().date_naive();
        // The doodle band and the greeting; InfoBars only while something is wrong.
        let needs = self.needs_you(cx);
        let mut out: Vec<AnyElement> = vec![self.greeting_header(!needs.is_empty(), cx)];
        out.extend(needs);

        // The one thing Voxa does: on top while History is empty (or the tour points at it),
        // otherwise first under Good to know, below the stats and Recent.
        let on_top = shortcut_card_on_top(entries.is_empty(), self.tour_step().is_some());
        let shortcut_card = div()
            .relative()
            .child(self.mark("ready"))
            .mt(px(if on_top { 16. } else { 0. }))
            .px(px(24.))
            .py(px(22.))
            .rounded(px(8.))
            .bg(rgb(p().card))
            .border_1()
            .border_color(rgba(p().card_border_a))
            .flex()
            .items_center()
            .gap(px(24.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(div().text_size(px(20.)).line_height(px(28.)).font_weight(FontWeight::SEMIBOLD).child("Click where you want to type, press your shortcut, and talk."))
                    .child(div().mt(px(6.)).text_size(px(13.)).text_color(rgb(p().muted)).child("Press it again to finish. Esc cancels. Works in every app.")),
            )
            .child(div().relative().child(self.mark("keys")).flex().gap(px(6.)).children(shortcut.split('+').map(|k| {
                div().h(px(48.)).min_w(px(48.)).px(px(14.)).flex().items_center().justify_center().rounded(px(6.)).bg(rgb(p().page)).border_1().border_b_4().border_color(rgba(p().key_line_a)).text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(k.to_string())
            })))
            .into_any_element();
        let mut shortcut_card = Some(shortcut_card);
        if on_top {
            out.extend(shortcut_card.take());
        }

        // The tour's practice box: a real paste target inside Voxa.
        if matches!(self.tour_step(), Some(tour::Step::Shortcut | tour::Step::Practice)) {
            let since = self.tour.as_ref().map(|t| t.since).unwrap_or(0);
            let got = entries.iter().rev().find(|e| e.id > since && !e.text.is_empty()).map(|e| e.text.clone());
            out.push(
                div()
                    .relative()
                    .child(self.mark("practice"))
                    .mt(px(3.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgba(if got.is_some() { p().good_line_a } else { p().line_input_a }))
                    .bg(rgb(p().card))
                    .child(div().px(px(16.)).py(px(8.)).border_b_1().border_color(rgba(p().card_border_a)).text_size(px(12.)).text_color(rgb(p().muted)).child("Practice"))
                    .child(div().px(px(16.)).py(px(14.)).min_h(px(70.)).text_size(px(16.)).line_height(px(24.)).text_color(rgb(if got.is_some() { p().text } else { p().muted })).child(got.unwrap_or_else(|| "Your words will appear here.".into())))
                    .into_any_element(),
            );
        }

        // Today and this week at a glance.
        let day = store::stats(&entries, today, today, today);
        let week = store::stats(&entries, today - chrono::Duration::days(6), today, today);
        out.push(
            div()
                .mt(px(3.))
                .flex()
                .gap(px(3.))
                .child(Self::stat_card(fmt_thousands(day.words), "words today"))
                .child(Self::stat_card(fmt_thousands(week.words), "words in the last 7 days"))
                .child(Self::stat_card(format!("{} day{}", week.streak_days, if week.streak_days == 1 { "" } else { "s" }), "in a row"))
                .into_any_element(),
        );

        // Recent dictations.
        let recent: Vec<store::Entry> = entries.iter().rev().take(4).cloned().collect();
        out.push(
            section("Recent")
                .flex()
                .items_center()
                .justify_between()
                .child(div().id("see-all").text_size(px(13.)).font_weight(FontWeight::NORMAL).text_color(rgb(p().accent)).cursor_pointer().child("See all in History").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.go(Page::History, cx))))
                .into_any_element(),
        );
        if recent.is_empty() {
            out.push(div().text_size(px(14.)).text_color(rgb(p().muted)).child(format!("Nothing yet. Press {shortcut} anywhere and your words show up here.")).into_any_element());
        }
        for e in &recent {
            out.push(self.history_row(e, cx));
        }

        // Things worth knowing.
        out.push(section("Good to know").into_any_element());
        if let Some(c) = shortcut_card.take() {
            out.push(div().mb(px(3.)).child(c).into_any_element());
        }
        let tip = |glyph: char, title: &str, body: &str| {
            div()
                .flex_1()
                .min_w(px(0.))
                .px(px(16.))
                .py(px(14.))
                .bg(rgb(p().card))
                .border_1()
                .border_color(rgba(p().card_border_a))
                .rounded(px(4.))
                .child(div().flex().items_center().gap(px(8.)).text_color(rgb(p().accent)).child(icon(glyph, 14.)).child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(p().text)).child(title.to_string())))
                .child(div().mt(px(6.)).text_size(px(13.)).line_height(px(19.)).text_color(rgb(p().muted)).child(body.to_string()))
        };
        out.push(
            div()
                .flex()
                .gap(px(3.))
                .child(tip(I_KEEP, "Nothing is lost", "If you're signed out, offline or switch apps, your words wait in History."))
                .child(tip(I_TEXT, "Long takes work", "Pauses are trimmed before sending, so a long ramble still goes through."))
                .child(tip(I_SETTINGS, "Make it yours", "Change the shortcut, remove filler words, or keep history longer in Settings."))
                .into_any_element(),
        );
        out.push(div().h(px(24.)).into_any_element());
        out
    }

    /// "Your birthday" (day and month, optional) and, once added, "Wish me on my birthday": the
    /// same rows as Android's Settings. Stored in settings.json; the tray shows the wish.
    fn birthday_rows(&self, s: &Settings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let text = |h: &str, sub: String| {
            div().flex_1().min_w(px(0.)).child(div().text_size(px(14.)).line_height(px(20.)).child(h.to_string())).child(div().mt(px(1.)).text_size(px(12.)).line_height(px(16.)).text_color(rgb(p().muted)).child(sub))
        };
        let Some(b) = s.birthday() else {
            return vec![
                card()
                    .mb(px(3.))
                    .child(icon(I_GIFT, 18.).w(px(20.)))
                    .child(text("Your birthday", "Voxa will wish you on the day. Day and month only, and it stays on this PC.".into()))
                    .child(wbtn("bday-add", "Add", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.voxa.update(cx, |v, cx| {
                            v.update_settings(
                                |s| {
                                    s.birthday_month = 1;
                                    s.birthday_day = 1;
                                },
                                cx,
                            )
                        })
                    })))
                    .into_any_element(),
            ];
        };
        let step = |field: u8, delta: i32| {
            move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                this.voxa.update(cx, |v, cx| v.update_settings(|s| store::step_birthday(s, field, delta), cx));
            }
        };
        let label = Settings::birthday_label(b.month, b.day);
        let month = label.split_once(' ').map(|(_, m)| m.to_string()).unwrap_or_default();
        let stepper = |id: &str, value: String, w: f32, field: u8, tips: (&'static str, &'static str), cx: &mut Context<Self>| {
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .child(self.icon_btn(format!("{id}-prev"), I_PREV, tips.0, false, cx.listener(step(field, -1))))
                .child(div().w(px(w)).flex().justify_center().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(value))
                .child(self.icon_btn(format!("{id}-next"), I_NEXT, tips.1, false, cx.listener(step(field, 1))))
        };
        let controls = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(stepper("bday-day", b.day.to_string(), 28., 0, ("A day earlier", "A day later"), cx))
            .child(stepper("bday-month", month, 84., 1, ("The month before", "The month after"), cx))
            .child(wbtn("bday-remove", "Remove", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.voxa.update(cx, |v, cx| {
                    v.update_settings(
                        |s| {
                            s.birthday_month = 0;
                            s.birthday_day = 0;
                        },
                        cx,
                    )
                })
            })));
        vec![
            card().mb(px(3.)).child(icon(I_GIFT, 18.).w(px(20.))).child(text("Your birthday", format!("{label}. Voxa will wish you on the day"))).child(controls).into_any_element(),
            card()
                .mb(px(3.))
                .child(div().w(px(20.)))
                .child(text("Wish me on my birthday", "A notification at midnight on the day".into()))
                .child(toggle("bday-wish", s.birthday_wish).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.update_settings(|s| s.birthday_wish = !s.birthday_wish, cx)))))
                .into_any_element(),
        ]
    }

    fn settings(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let v = self.voxa.read(cx);
        let s = v.settings.clone();
        let session = v.readiness().session;
        let mic = v.mic_name.clone();
        let autostart = v.start_with_windows;
        let count = v.history.entries.len();
        let settings_error = v.settings_error.clone();
        let mb = v.history.audio_bytes() as f64 / 1e6;
        let row_text = |h: &str, sub: String| {
            div().flex_1().min_w(px(0.)).child(div().text_size(px(14.)).line_height(px(20.)).child(h.to_string())).child(div().mt(px(1.)).text_size(px(12.)).line_height(px(16.)).text_color(rgb(p().muted)).child(sub))
        };
        let mut out: Vec<AnyElement> = vec![div().text_size(px(28.)).line_height(px(36.)).font_weight(FontWeight::SEMIBOLD).child("Settings").into_any_element()];
        if let Some(e) = settings_error {
            out.push(info_bar(Bar::Error, "Settings not saved", &e, None, None).into_any_element());
        }

        out.push(section("Account").mt(px(16.)).into_any_element());
        let (acct, btn) = match session {
            Session::Valid => (
                "Signed in. Voxa sends what you say while dictating to ChatGPT to turn it into text. Nothing else leaves this PC.".to_string(),
                wbtn("signout", "Sign out", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.sign_out(cx)))),
            ),
            Session::Expired => (
                "Signed out. Voxa sends what you say while dictating to ChatGPT to turn it into text.".to_string(),
                wbtn("signin", "Sign in", true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.sign_in(cx)))),
            ),
            Session::Unknown => ("Checking your sign-in...".to_string(), wbtn("signin", "Sign in", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.sign_in(cx))))),
        };
        let account = self.voxa.read(cx).account().filter(|_| session == Session::Valid);
        match account {
            Some(a) => {
                let avatar_file = crate::data_dir().join("avatar.png");
                let initial = a.name.chars().next().or(a.email.chars().next()).map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                let avatar = if avatar_file.exists() {
                    div().size(px(48.)).flex_none().rounded_full().overflow_hidden().child(gpui::img(avatar_file).size(px(48.)).rounded_full())
                } else {
                    div().size(px(48.)).flex_none().rounded_full().bg(rgb(crate::theme::AVATAR_FILL)).text_color(rgb(0xFFFFFF)).text_size(px(20.)).flex().items_center().justify_center().child(initial)
                };
                out.push(
                    card()
                        .mb(px(3.))
                        .py(px(16.))
                        .child(avatar)
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(if a.name.is_empty() { a.email.clone() } else { a.name.clone() }))
                                .child(div().text_size(px(13.)).text_color(rgb(p().muted)).child(a.email.clone()))
                                .child(
                                    div()
                                        .mt(px(6.))
                                        .flex()
                                        .gap(px(6.))
                                        .child(div().px(px(8.)).py(px(2.)).rounded(px(10.)).bg(rgb(p().plan_bg)).text_color(rgb(p().plan_text)).text_size(px(12.)).child(a.plan_label()))
                                        .child(div().px(px(8.)).py(px(2.)).rounded(px(10.)).bg(rgb(p().signed_bg)).text_color(rgb(p().signed_text)).text_size(px(12.)).child("Signed in")),
                                ),
                        )
                        .child(btn)
                        .into_any_element(),
                );
                out.push(div().mb(px(3.)).px(px(16.)).py(px(10.)).text_size(px(12.)).text_color(rgb(p().muted)).child(acct).into_any_element());
            }
            None => out.push(card().mb(px(3.)).child(icon(I_ACCOUNT, 18.).w(px(20.))).child(row_text("ChatGPT", acct)).child(btn).into_any_element()),
        }
        out.extend(self.birthday_rows(&s, cx));

        out.push(section("Dictation").into_any_element());
        let shortcut_right = if self.capturing {
            div().flex().items_center().gap(px(10.)).text_size(px(14.)).text_color(rgb(p().accent)).child("Press the new shortcut...").child(
                wbtn("cancel-capture", "Cancel", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.stop_capture(cx);
                    cx.notify();
                })),
            )
        } else {
            div().flex().items_center().gap(px(12.)).child(keycaps(&s.hotkey)).child(wbtn("change-hotkey", "Change", false).on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.capturing = true;
                this.hotkey_error = None;
                this.voxa.update(cx, |v, _| v.pause_hotkey(true));
                // Keep the shortcut paused while waiting; if this window closes, the tray resumes it.
                cx.spawn(async move |this, cx| loop {
                    cx.background_executor().timer(std::time::Duration::from_secs(10)).await;
                    let still = this.update(cx, |h, cx| {
                        if h.capturing {
                            h.voxa.update(cx, |v, _| v.pause_hotkey(true));
                        }
                        h.capturing
                    });
                    if !matches!(still, Ok(true)) {
                        break;
                    }
                })
                .detach();
                window.focus(&this.focus);
                cx.notify();
            })))
        };
        let sub = self.hotkey_error.clone().unwrap_or_else(|| "Press to start, press again to stop. Esc cancels while recording.".into());
        out.push(card().relative().child(self.mark("settings-shortcut")).mb(px(3.)).child(icon(I_KEYBOARD, 18.).w(px(20.))).child(row_text("Shortcut", sub)).child(shortcut_right).into_any_element());
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_POINTER, 18.).w(px(20.)))
                .child(row_text("Hold to talk", "Hold the shortcut while you talk and let go to finish. A quick tap still starts and stops.".into()))
                .child(toggle("hold-to-talk", s.hold_to_talk).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.update_settings(|s| s.hold_to_talk = !s.hold_to_talk, cx)))))
                .into_any_element(),
        );
        // macOS: pasting needs a permission with a frightening name, so it is a choice, explained here.
        let mac = cfg!(target_os = "macos");
        let allowed = !mac || crate::os::accessibility_trusted();
        let finish = crate::rules::Finish::now(s.type_for_me, crate::rules::pastes_for_user(mac, s.paste_for_me, || allowed));
        let pastes = finish == crate::rules::Finish::Paste;
        if mac {
            use crate::rules::{Finish, Typing};
            let typing = self.voxa.read(cx).typing;
            let mut ways = div().flex().flex_none().gap(px(6.));
            for (i, way) in [Finish::Copy, Finish::Type, Finish::Paste].into_iter().enumerate() {
                if way == Finish::Type && !crate::os::can_type() {
                    continue;
                }
                ways = ways.child(self.chip(SharedString::from(format!("finish-{i}")), way.label(), finish == way, cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.voxa.update(cx, |v, cx| v.update_settings(|s| way.choose(s), cx));
                })));
            }
            out.push(
                card()
                    .mb(px(3.))
                    .child(icon(I_SEND, 18.).w(px(20.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(row_text("When you finish", crate::rules::finish_text(finish, typing, allowed, crate::os::paste_access_page())))
                            .child(ways),
                    )
                    .children((finish == Finish::Type && typing != Typing::On).then(|| wbtn("typing-access", "Open settings", false).on_click(|_, _, _| crate::os::open_keyboard_settings())))
                    .children((pastes && !allowed).then(|| wbtn("paste-access", "Open settings", false).on_click(|_, _, _| crate::os::ask_to_paste())))
                    .into_any_element(),
            );
        }
        if pastes {
            out.push(
                card()
                    .mb(px(3.))
                    .child(icon(I_COPY, 18.).w(px(20.)))
                    .child(row_text(
                        "Keep on the clipboard",
                        if s.keep_on_clipboard { format!("After pasting, your words stay copied: press {} to paste them again anywhere.", if cfg!(target_os = "macos") { "Cmd+V" } else { "Ctrl+V" }) } else { "After pasting, Voxa puts back whatever you had copied before.".to_string() },
                    ))
                    .child(toggle("keep-clipboard", s.keep_on_clipboard).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.update_settings(|s| s.keep_on_clipboard = !s.keep_on_clipboard, cx)))))
                    .into_any_element(),
            );
        }
        // Microphone: follow the system, or pick one; the list has a live meter.
        let chosen = s.mic_device.clone();
        let mic_sub = match &chosen {
            None => "Follows your system's default microphone: plug in a headset and Voxa uses it.".to_string(),
            Some(_) => "If it's unplugged, Voxa uses the system default until it's back.".to_string(),
        };
        let open = self.mic_picker.is_some();
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_MIC, 18.).w(px(20.)))
                .child(row_text("Microphone", mic_sub))
                .child(div().flex_none().max_w(px(240.)).text_size(px(13.)).text_color(rgb(p().muted)).child(match &chosen {
                    None => format!("System default ({mic})"),
                    Some(n) => n.clone(),
                }))
                .child(wbtn("mic-change", if open { "Done" } else { "Change" }, false).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if this.mic_picker.is_some() {
                        this.mic_picker = None;
                        this.voxa.update(cx, |v, cx| v.mic_test(false, cx));
                    } else {
                        this.mic_picker = Some(crate::audio::input_devices());
                        this.voxa.update(cx, |v, cx| v.mic_test(true, cx));
                    }
                    cx.notify();
                })))
                .into_any_element(),
        );
        if let Some(devices) = self.mic_picker.clone() {
            let (levels, testing_name) = {
                let v = self.voxa.read(cx);
                (v.levels.iter().copied().collect::<Vec<f32>>(), v.mic_name.clone())
            };
            let tick = levels.len().saturating_sub(1);
            let mut list = div()
                .mb(px(3.))
                .px(px(16.))
                .py(px(12.))
                .rounded(px(4.))
                .bg(rgb(p().card))
                .border_1()
                .border_color(rgba(p().card_border_a))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .pb(px(10.))
                        .mb(px(6.))
                        .border_b_1()
                        .border_color(rgba(p().card_border_a))
                        .child(div().text_size(px(12.)).text_color(rgb(p().muted)).child("Say something:"))
                        .child(crate::ink_line_faded(levels, tick, false))
                        .child(div().flex_1().min_w(px(0.)).text_size(px(12.)).text_color(rgb(p().muted)).child(testing_name)),
                );
            let options: Vec<Option<String>> = std::iter::once(None).chain(devices.into_iter().map(Some)).collect();
            for (i, opt) in options.into_iter().enumerate() {
                let selected = opt == chosen;
                let label = match &opt {
                    None => "System default (follows your sound settings)".to_string(),
                    Some(n) => n.clone(),
                };
                list = list.child(
                    div()
                        .id(SharedString::from(format!("mic-opt-{i}")))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(8.))
                        .py(px(8.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p().hover)))
                        .child(div().w(px(16.)).text_color(rgb(p().accent)).child(if selected { icon(I_CHECK, 12.) } else { div() }))
                        .child(div().text_size(px(14.)).when(selected, |d| d.font_weight(FontWeight::SEMIBOLD)).child(label))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let pick = opt.clone();
                            this.voxa.update(cx, |v, cx| {
                                v.update_settings(|s| s.mic_device = pick, cx);
                                // Restart the live test on the newly chosen mic.
                                v.mic_test(false, cx);
                                v.mic_test(true, cx);
                            });
                        })),
                );
            }
            out.push(list.into_any_element());
        }
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_TEXT, 18.).w(px(20.)))
                .child(row_text("Remove filler words", "Takes out \"um\", \"uh\" and \"hmm\". Off keeps your words exactly as spoken.".into()))
                .child(toggle("fillers", s.remove_fillers).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.update_settings(|s| s.remove_fillers = !s.remove_fillers, cx)))))
                .into_any_element(),
        );

        out.push(section("Privacy").into_any_element());
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_KEEP, 18.).w(px(20.)))
                .child(row_text("Keep history", "Text and audio stay on this PC. Older dictations are deleted.".into()))
                .child(
                    div()
                        .id("keep")
                        .h(px(32.))
                        .min_w(px(150.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.))
                        .rounded(px(4.))
                        .bg(rgb(p().card))
                        .border_1()
                        .border_b_2()
                        .border_color(rgba(p().line_input_a))
                        .text_size(px(14.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p().hover)))
                        .child(Settings::keep_label(s.keep_days))
                        .child(icon(I_DOWN, 10.).text_color(rgb(p().muted)))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.voxa.update(cx, |v, cx| {
                                let c = Settings::KEEP_CHOICES;
                                let next = c[(c.iter().position(|d| *d == v.settings.keep_days).unwrap_or(0) + 1) % c.len()];
                                v.update_settings(|s| s.keep_days = next, cx);
                            })
                        })),
                )
                .into_any_element(),
        );
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_KEEP, 18.).w(px(20.)))
                .child(row_text("Keep recordings", "Older recordings are deleted to save space; their text stays in History.".into()))
                .child(wbtn("keep-audio", if s.keep_audio_days == 0 { "As long as the text".to_string() } else { format!("{} days", s.keep_audio_days) }, false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.voxa.update(cx, |v, cx| {
                        let c = Settings::AUDIO_CHOICES;
                        let next = c[(c.iter().position(|d| *d == v.settings.keep_audio_days).unwrap_or(c.len() - 1) + 1) % c.len()];
                        v.update_settings(|s| s.keep_audio_days = next, cx);
                    })
                })))
                .into_any_element(),
        );
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_DELETE, 18.).w(px(20.)))
                .child(row_text("Free up space", format!("Recordings use {mb:.1} MB. Delete the ones older than 30 days and keep their text.")))
                .child(wbtn("free-space", "Delete old recordings", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.voxa.update(cx, |v, cx| v.delete_old_audio(30, cx));
                })))
                .into_any_element(),
        );
        let delete = if self.confirm_delete {
            div()
                .flex()
                .gap(px(8.))
                .child(wbtn("delete-cancel", "Cancel", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.confirm_delete = false;
                    cx.notify();
                })))
                .child(wbtn("delete-confirm", format!("Delete {count} dictation{}", if count == 1 { "" } else { "s" }), true).bg(rgb(p().danger)).text_color(rgb(p().on_danger)).hover(|s| s.bg(rgb(p().danger_hover))).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.confirm_delete = false;
                    this.voxa.update(cx, |v, cx| v.delete_history(cx));
                })))
        } else {
            div().child(wbtn("delete", "Delete all", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.confirm_delete = true;
                cx.notify();
            })))
        };
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_DELETE, 18.).w(px(20.)))
                .child(row_text("Delete history", format!("{count} dictation{} and {mb:.1} MB of recordings on this PC", if count == 1 { "" } else { "s" })))
                .child(delete)
                .into_any_element(),
        );

        out.push(section("System").into_any_element());
        let mut looks = div().flex().gap(px(6.));
        for (i, a) in store::Appearance::ALL.into_iter().enumerate() {
            let label = match a {
                store::Appearance::System => "System",
                other => other.label(),
            };
            looks = looks.child(self.chip(SharedString::from(format!("appearance-{i}")), label, s.appearance == a, cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.voxa.update(cx, |v, cx| v.update_settings(|s| s.appearance = a, cx));
            })));
        }
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_COLOR, 18.).w(px(20.)))
                .child(row_text("Appearance", format!("{}. Voxa's window and the recording strip both follow it.", s.appearance.label())))
                .child(looks)
                .into_any_element(),
        );
        let (auto_title, auto_sub) = if crate::update::INSTALLS {
            ("Update automatically", "Voxa installs new versions by itself when you're not using it, then starts again in a few seconds.")
        } else {
            ("Check for updates automatically", "Voxa tells you when a new version is out. You replace the app yourself.")
        };
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_SYNC, 18.).w(px(20.)))
                .child(row_text(auto_title, auto_sub.into()))
                .child(toggle("auto-update", s.auto_update).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.update_settings(|s| s.auto_update = !s.auto_update, cx)))))
                .into_any_element(),
        );
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_POWER, 18.).w(px(20.)))
                .child(row_text(crate::os::START_AT_LOGIN, crate::os::START_AT_LOGIN_SUB.into()))
                .child(toggle("autostart", autostart).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.set_autostart(!v.start_with_windows, cx)))))
                .into_any_element(),
        );
        out.push(section("Help").into_any_element());
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_HELP, 18.).w(px(20.)))
                .child(row_text("Take the tour again", "How to dictate, what the strip shows, and your shortcut".into()))
                .child(wbtn("rerun-setup", "Start tour", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.start_tour(cx))))
                .into_any_element(),
        );
        let u = self.voxa.read(cx).update_view().clone();
        let status = if u.status.is_empty() { "Voxa checks for updates once a day.".to_string() } else { u.status.clone() };
        let mut buttons = div().flex().gap(px(8.));
        if u.can_restart {
            let label = u.version.as_ref().map_or("Restart and update".to_string(), |v| format!("Restart and update to {v}"));
            buttons = buttons.child(wbtn("restart-update", label, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.update_command(Command::InstallUpdateNow, cx)))));
        }
        if u.gave_up {
            let url = u.download_url.clone().unwrap_or_default();
            let label = u.version.as_ref().map_or("Download".to_string(), |v| format!("Download Voxa {v}"));
            buttons = buttons.child(wbtn("download-update", label, true).on_click(move |_, _, _| {
                if url.starts_with("https://github.com/blackscythe123/voxa/releases/download/") {
                    crate::os::open(std::ffi::OsStr::new(&url));
                }
            }));
        }
        // The button keeps its place (and focus) while checking; only its words change.
        buttons = buttons
            .child(wbtn("check-updates", if u.checking { "Checking..." } else { "Check for updates" }, false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.voxa.update(cx, |v, cx| v.update_command(Command::CheckForUpdates, cx))
            })))
            .child(wbtn("whats-new", "What's new", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.voxa.update(cx, |v, cx| v.update_command(Command::OpenReleaseNotes, cx)))));
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_SYNC, 18.).w(px(20.)))
                .child(row_text(&format!("Voxa {}", env!("CARGO_PKG_VERSION")), status))
                .child(buttons)
                .into_any_element(),
        );
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_DOCUMENT, 18.).w(px(20.)))
                .child(row_text("Open source licences", "Voxa's notice and the libraries, fonts and models it is built with".into()))
                .child(wbtn("open-licences", "View", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.go(Page::Licences, cx))))
                .into_any_element(),
        );
        out.push(
            card()
                .mb(px(3.))
                .child(icon(I_INFO, 18.).w(px(20.)))
                .child(row_text("Your data", "Your words go to ChatGPT only while you dictate. Everything else stays on this PC.".into()))
                .child(wbtn("open-logs", "Open data folder", false).on_click(cx.listener(|_, _: &ClickEvent, _, _| {
                    crate::os::open(crate::data_dir().as_os_str());
                })))
                .into_any_element(),
        );
        out.push(div().h(px(24.)).into_any_element());
        out
    }
}

impl Home {
    /// Settings, Open source licences: Voxa's NOTICE, then each library with its licence; a click
    /// on a library shows its licence text (docs/guardrails.md#11-licences).
    fn licences_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = vec![
            div()
                .id("licences-back")
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(13.))
                .text_color(rgb(p().accent))
                .cursor_pointer()
                .child(icon(I_BACK, 12.))
                .child("Settings")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.go(Page::Settings, cx)))
                .into_any_element(),
            div().mt(px(8.)).text_size(px(28.)).line_height(px(36.)).font_weight(FontWeight::SEMIBOLD).child("Open source licences").into_any_element(),
        ];
        let Some(n) = crate::licences::get() else {
            out.push(
                div()
                    .mt(px(12.))
                    .text_size(px(14.))
                    .text_color(rgb(p().text))
                    .child("The licences could not be read. They are also in THIRD_PARTY_NOTICES.txt with Voxa's source code.")
                    .into_any_element(),
            );
            return out;
        };
        out.push(section("Voxa").into_any_element());
        out.push(
            div()
                .id("voxa-notice")
                .p(px(16.))
                .bg(rgb(p().card))
                .border_1()
                .border_color(rgba(p().card_border_a))
                .rounded(px(4.))
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(rgb(p().text))
                .child(n.notice.trim_end().to_string())
                .into_any_element(),
        );
        out.push(section(format!("Built with {} open source components", n.libraries.len())).into_any_element());
        out.push(div().mt(px(-4.)).mb(px(8.)).text_size(px(12.)).text_color(rgb(p().muted)).child("Select one to read its licence.").into_any_element());
        let mut rows: Vec<AnyElement> = Vec::with_capacity(n.libraries.len());
        for (i, lib) in n.libraries.iter().enumerate() {
            let open = self.licence_open.contains(&i);
            let title = if lib.version.is_empty() { lib.name.clone() } else { format!("{} {}", lib.name, lib.version) };
            let mut row = div()
                .id(SharedString::from(format!("lib-{i}")))
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(16.))
                .py(px(8.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p().hover)))
                .child(div().flex_1().min_w(px(0.)).text_size(px(14.)).line_height(px(20.)).text_color(rgb(p().text)).child(title))
                .child(div().text_size(px(12.)).text_color(rgb(p().muted)).child(crate::licences::plain_licence(&lib.licence)))
                .child(icon(if open { I_UP } else { I_DOWN }, 10.).text_color(rgb(p().muted)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if !this.licence_open.remove(&i) {
                        this.licence_open.insert(i);
                    }
                    cx.notify();
                }));
            if i > 0 {
                row = row.border_t_1().border_color(rgba(p().card_border_a));
            }
            let mut block = div().flex().flex_col().child(row);
            if open {
                let mut body = div().px(px(16.)).pb(px(12.)).flex().flex_col().gap(px(8.));
                let what = if lib.source.is_empty() { lib.kind.clone() } else { format!("{}, {}", lib.kind, lib.source) };
                body = body.child(div().text_size(px(12.)).text_color(rgb(p().muted)).child(what));
                if !lib.note.is_empty() {
                    body = body.child(div().text_size(px(13.)).text_color(rgb(p().text)).child(lib.note.clone()));
                }
                for (k, &t) in lib.texts.iter().enumerate() {
                    let text: &'static str = n.texts[t].as_str();
                    let (head, more) = crate::licences::preview(text);
                    body = body.child(div().p(px(12.)).bg(rgb(p().page)).rounded(px(4.)).text_size(px(12.)).line_height(px(18.)).text_color(rgb(p().text)).child(head));
                    if more {
                        let name = format!("{}-{}-{k}", lib.name, lib.version);
                        body = body.child(
                            wbtn(SharedString::from(format!("lib-full-{i}-{k}")), "Open full text", false)
                                .on_click(move |_, _, _| crate::licences::open_full(&name, text)),
                        );
                    }
                }
                block = block.child(body);
            }
            rows.push(block.into_any_element());
        }
        out.push(
            div()
                .id("licences-list")
                .flex()
                .flex_col()
                .bg(rgb(p().card))
                .border_1()
                .border_color(rgba(p().card_border_a))
                .rounded(px(4.))
                .children(rows)
                .into_any_element(),
        );
        out.push(div().h(px(24.)).into_any_element());
        out
    }
}


fn fmt_thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_theme(window, cx);
        self.tour_check(cx);
        self.view_w = f32::from(window.viewport_size().width);
        let root = div()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .font_family(crate::os::UI_FONT)
            .text_color(rgb(p().text))
            .bg(rgb(p().nav));
        let content = match self.page {
            Page::Home => self.home(cx),
            Page::History => self.history(cx),
            Page::Insights => self.insights(cx),
            Page::Words => self.words_page(cx),
            Page::Detail(id) => self.detail(id, cx),
            Page::Licences => self.licences_page(cx),
            _ => self.settings(cx),
        };
        let nav = div()
            .w(px(240.))
            .flex_none()
            .h_full()
            .px(px(6.))
            .pt(px(4.))
            .pb(px(8.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(div().px(px(12.)).pt(px(8.)).pb(px(14.)).font_family(crate::os::BRAND_FONT).font_weight(FontWeight::SEMIBOLD).text_size(px(24.)).child("voxa"))
            .child(self.nav_item("nav-home", I_HOME, "Home", Page::Home, cx))
            .child(self.nav_item("nav-history", I_HISTORY, "History", Page::History, cx))
            .child(self.nav_item("nav-insights", I_INSIGHTS, "Insights", Page::Insights, cx))
            .child(self.nav_item("nav-words", I_WORDS, "Words", Page::Words, cx))
            .child(div().flex_1())
            .child(self.nav_item("nav-settings", I_SETTINGS, "Settings", Page::Settings, cx));
        root.flex().child(nav).child(
            div()
                // The licences page scrolls on its own, so it opens at the top and Settings keeps its place.
                .id(if self.page == Page::Licences { "page-licences" } else { "page" })
                .flex_1()
                // Without this the column grows to its widest row and runs off the window.
                .min_w(px(0.))
                .h_full()
                .overflow_y_scroll()
                .bg(rgb(p().page))
                .rounded_tl(px(8.))
                .border_t_1()
                .border_l_1()
                .border_color(rgba(p().card_border_a))
                .px(px(40.))
                .pt(px(28.))
                .pb(px(30.))
                .children(content),
        )
        .children(self.tour_overlay(window, cx))
        .children(self.splash_overlay(window, cx))
        .when(self.doodle_moving(), |d| {
            window.request_animation_frame();
            d
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Microsoft's names for the Segoe Fluent Icons glyphs Voxa draws, read from
    /// learn.microsoft.com/windows/apps/design/style/segoe-fluent-icons-font on 2026-11-28.
    /// A new icon is added here only after looking its name up there.
    const REVIEWED_ICONS: &[(u32, &str)] = &[
        (0xE70D, "ChevronDown"),
        (0xE70E, "ChevronUp"),
        (0xE70F, "Edit"),
        (0xE711, "Cancel"),
        (0xE713, "Settings"),
        (0xE71A, "Stop"),
        (0xE720, "Microphone"),
        (0xE721, "Search"),
        (0xE724, "Send"),
        (0xE72A, "Forward"),
        (0xE72B, "Back"),
        (0xE72C, "Refresh"),
        (0xE72E, "Lock"),
        (0xE73E, "CheckMark"),
        (0xE74D, "Delete"),
        (0xE765, "KeyboardClassic"),
        (0xE768, "Play"),
        (0xE76B, "ChevronLeft"),
        (0xE76C, "ChevronRight"),
        (0xE77B, "Contact"),
        (0xE790, "Color"),
        (0xE7C9, "TouchPointer"),
        (0xE7E8, "PowerButton"),
        (0xE80F, "Home"),
        (0xE81C, "History"),
        (0xE82D, "Dictionary"),
        (0xE838, "FolderOpen"),
        (0xE892, "Previous"),
        (0xE893, "Next"),
        (0xE895, "Sync"),
        (0xE897, "Help"),
        (0xE8A5, "Document"),
        (0xE8C8, "Copy"),
        (0xE8CB, "Sort"),
        (0xE8D2, "Font"),
        (0xE916, "Stopwatch"),
        (0xE946, "Info"),
        (0xE9D2, "AreaChart"),
        (0xF133, "GiftboxOpen"),
    ];

    /// Glyphs of the icon font that are letters, not pictures: the input language and input
    /// method indicators. E88C (LanguageCht) is the Chinese character the birthday row showed.
    const TEXT_GLYPHS: &[u32] = &[0xE7DE, 0xE87C, 0xE87D, 0xE87E, 0xE87F, 0xE88B, 0xE88C, 0xE88D, 0xE97D, 0xE981, 0xE984, 0xE985, 0xE989, 0xE98A, 0xF698];

    /// Every private use code point in the app's code (outside tests): (file, line, code point).
    fn icon_code_points() -> Vec<(String, String, u32)> {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).expect("src dir").flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let mut files = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        assert!(files.len() > 10, "found the app's sources");
        let pua = |c: u32| (0xE000..=0xF8FF).contains(&c);
        let mut out = Vec::new();
        for f in files {
            let src = std::fs::read_to_string(&f).expect("read source");
            let src = src.split("#[cfg(test)]").next().unwrap_or(&src);
            let name = f.file_name().unwrap().to_string_lossy().to_string();
            for line in src.lines() {
                let mut rest = line;
                while let Some(i) = rest.find("\\u{") {
                    rest = &rest[i + 3..];
                    let hex: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
                    if let Ok(c) = u32::from_str_radix(&hex, 16) {
                        if pua(c) {
                            out.push((name.clone(), line.trim().to_string(), c));
                        }
                    }
                }
                for ch in line.chars().filter(|c| pua(*c as u32)) {
                    out.push((name.clone(), line.trim().to_string(), ch as u32));
                }
            }
        }
        out
    }

    /// The birthday row drew a Chinese character: E88C is in the icon font, but it is LanguageCht,
    /// not a gift, and a range check passed it. Every icon code point anywhere in desktop/app/src
    /// is an `I_` constant in home.rs with Microsoft's glyph name after it, the pair is in
    /// [`REVIEWED_ICONS`], and none is a letter glyph. Marks like "!" are vectors, never `icon('!')`.
    #[test]
    fn every_icon_is_a_reviewed_segoe_fluent_picture() {
        let found = icon_code_points();
        assert!(found.iter().any(|(_, _, c)| *c == I_GIFT as u32), "the scan sees the icon constants");
        for (file, line, c) in &found {
            let at = format!("{file}: {line}");
            assert!(file == "home.rs" && line.starts_with("const I_"), "icon code point U+{c:04X} outside an I_ constant in home.rs: {at}");
            assert!(!TEXT_GLYPHS.contains(c), "U+{c:04X} is a letter glyph of the icon font, not a picture: {at}");
            let named = line.rsplit("// ").next().unwrap_or("").trim();
            let reviewed = REVIEWED_ICONS.iter().find(|(r, _)| r == c).unwrap_or_else(|| panic!("U+{c:04X} is not in REVIEWED_ICONS; look its name up first: {at}"));
            assert_eq!(named, reviewed.1, "the comment names the glyph Microsoft gives U+{c:04X}: {at}");
        }
        for src in [include_str!("home.rs"), include_str!("home/tour.rs"), include_str!("home/greet_view.rs")] {
            let src = src.split("#[cfg(test)]").next().unwrap_or(src);
            assert!(!src.contains("icon('"), "icon() takes an I_ constant, never a literal");
        }
        assert_eq!(I_GIFT, '\u{F133}', "the birthday row draws GiftboxOpen");
    }

    #[test]
    fn the_icon_guard_catches_the_chinese_glyph() {
        assert!(TEXT_GLYPHS.contains(&0xE88C));
        assert!(!REVIEWED_ICONS.iter().any(|(c, _)| TEXT_GLYPHS.contains(c)), "no reviewed icon is a letter glyph");
    }

    /// Home's order (the owner, 2026-11-28): hero, stats, Recent, then Good to know led by the
    /// shortcut card; on a first run (empty History) or during the tour the card is on top.
    #[test]
    fn the_shortcut_card_leads_home_only_while_history_is_empty() {
        assert!(shortcut_card_on_top(true, false));
        assert!(shortcut_card_on_top(false, true));
        assert!(shortcut_card_on_top(true, true));
        assert!(!shortcut_card_on_top(false, false));
    }

    #[test]
    fn shortcuts_need_ctrl_or_alt_and_a_real_key() {
        let m = |control, alt, shift| gpui::Modifiers { control, alt, shift, ..Default::default() };
        assert_eq!(shortcut_from(&m(true, true, false), "space").as_deref(), Some("Ctrl+Alt+Space"));
        assert_eq!(shortcut_from(&m(true, false, true), "d").as_deref(), Some("Ctrl+Shift+D"));
        assert_eq!(shortcut_from(&m(false, true, false), "f9").as_deref(), Some("Alt+F9"));
        assert_eq!(shortcut_from(&m(false, false, true), "d"), None, "shift alone would hijack typing");
        assert_eq!(shortcut_from(&m(true, false, false), "escape"), None);
    }

    #[test]
    fn thousands() {
        assert_eq!(fmt_thousands(2418), "2,418");
        assert_eq!(fmt_thousands(999), "999");
        assert_eq!(fmt_thousands(1_000_000), "1,000,000");
    }
}

/// Where Home's shortcut card goes: on top while History is empty (the most useful thing on a first
/// run) or while the tour points at it; otherwise first under Good to know, so the hero and the
/// stats lead (the owner's order, 2026-11-28).
fn shortcut_card_on_top(history_empty: bool, touring: bool) -> bool {
    history_empty || touring
}

/// Plain tooltip.
struct Tip(&'static str);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().px(px(8.)).py(px(4.)).rounded(px(4.)).bg(rgb(p().card)).border_1().border_color(rgba(p().line_strong_a)).shadow_md().font_family(crate::os::UI_FONT).text_size(px(12.)).text_color(rgb(p().text)).child(self.0)
    }
}
