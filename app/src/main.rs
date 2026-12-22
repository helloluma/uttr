//! uttr: hold a key, talk, let go, and the text is typed into the app in front.
//! It lives in the menu bar (the tray on Windows), shows a small pill while it listens, and
//! has one window: setup, the totals, the history and the settings.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dictation;
mod hold;
mod mic;
mod paste;
mod store;
mod system;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use handy_keys::{Hotkey, Modifiers};
use serde_json::{json, Value};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Emitter, Manager, Monitor, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};

/// The keys offered for holding and the names the menu shows; the first is the default.
/// Right-hand keys only: the left ones are in too many shortcuts.
#[cfg(target_os = "macos")]
const HOLD_KEYS: &[(&str, &str)] = &[("Fn", "Fn (Globe)"), ("OptRight", "Right Option"), ("CmdRight", "Right Command"), ("CtrlRight", "Right Control")];
// Right Alt is not offered until it is tried on a PC: letting go of a lone Alt opens the window's menu there.
#[cfg(not(target_os = "macos"))]
const HOLD_KEYS: &[(&str, &str)] = &[("CtrlRight", "Right Ctrl")];

const LIVE_ICON: &[u8] = include_bytes!("../icons/tray-live.png");
/// On a Mac the resting icon is drawn as a template: the menu bar tints it for light and dark.
#[cfg(target_os = "macos")]
const REST_ICON: &[u8] = include_bytes!("../icons/tray-template.png");
#[cfg(not(target_os = "macos"))]
const REST_ICON: &[u8] = include_bytes!("../icons/tray-idle.png");

/// The pill's window in points. The pill is drawn at its bottom (38 points up, see pill.css)
/// and a notice, when there is one, above the pill.
const PILL_WINDOW: (f64, f64) = (400.0, 220.0);
/// The gap between that window and the bottom of the screen's usable area (above the Dock).
const PILL_LIFT: f64 = 66.0;

/// What the pill shows. A key being held wins over a text still on its way.
fn pill_state(holding: bool, pending: usize) -> &'static str {
    match (holding, pending) {
        (true, _) => "listening",
        (false, 0) => "idle",
        (false, _) => "working",
    }
}

fn modifiers(name: &str) -> Option<Modifiers> {
    name.parse::<Hotkey>().ok().filter(|hotkey| hotkey.key.is_none()).map(|hotkey| hotkey.modifiers)
}

/// The hold key a name stands for: the name it is saved under, the key, and the words that show it.
/// `name` is one of the keys offered, or a key of the person's own as the window's page hears it
/// (see `hold::parse`). Err is the one sentence the window shows when it cannot be the hold key.
fn hold_key(name: &str) -> Result<(String, Hotkey, String), String> {
    let offered = |&(name, label): &(&str, &str)| Some((name.to_string(), Hotkey { modifiers: modifiers(name)?, key: None }, label.to_string()));
    if let Some(found) = HOLD_KEYS.iter().find(|key| key.0 == name).and_then(offered) {
        return Ok(found);
    }
    let own = hold::parse(name)?;
    if own.key.is_some() {
        return Ok((name.to_string(), own, hold::label(own)));
    }
    // A modifier by itself is the hold key only as one of the keys offered.
    HOLD_KEYS.iter().filter_map(offered).find(|key| key.1 == own).ok_or_else(|| "That key can't be held by itself. Pick one from the list.".to_string())
}

/// A JSON file's contents, or null when it is missing or unreadable.
fn read(path: &Path) -> Value {
    std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or(Value::Null)
}

/// The hold key. It can be changed from the menu and from the window, and both stay in step.
struct HoldKey {
    key: Arc<Mutex<Hotkey>>,
    /// Until when the window is hearing a new hold key (see `hearing_key`).
    hearing: Arc<Mutex<Instant>>,
    /// The name it is saved under (a key offered, or the person's own) and the words that show it.
    shown: Mutex<(String, String)>,
    checks: Vec<CheckMenuItem<Wry>>,
    submenu: Submenu<Wry>,
    settings: PathBuf,
}

impl HoldKey {
    /// Err says why `name` cannot be the hold key (see `hold_key`). With a key of the person's
    /// own in use, none of the keys offered is checked in the menu.
    fn pick(&self, name: &str) -> Result<(), String> {
        let (name, key, label) = hold_key(name)?;
        *self.key.lock().unwrap() = key;
        for (check, other) in self.checks.iter().zip(HOLD_KEYS) {
            let _ = check.set_checked(other.0 == name);
        }
        let _ = self.submenu.set_text(format!("Hold key: {label}"));
        let _ = std::fs::write(&self.settings, json!({ "hold_key": name }).to_string());
        *self.shown.lock().unwrap() = (name, label);
        Ok(())
    }
}

/// What the window's page can reach.
struct Desk {
    data: PathBuf,
    hold: HoldKey,
}

/// Everything the window shows, in one answer.
#[tauri::command]
fn overview(desk: State<Desk>) -> Value {
    let (hold_key, hold_label) = desk.hold.shown.lock().unwrap().clone();
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "mac": cfg!(target_os = "macos"),
        "holdKeys": HOLD_KEYS.iter().map(|(name, label)| json!({ "name": name, "label": label })).collect::<Vec<_>>(),
        "holdKey": hold_key,
        "holdLabel": hold_label,
        "feedback": system::feedback().is_some(),
        "hasKey": dictation::api_key(&desk.data).is_some(),
        "microphone": system::microphone(),
        "accessibility": system::accessibility(),
        "stats": read(&desk.data.join("stats.json")),
        "history": read(&desk.data.join("history.json")),
    })
}

#[tauri::command]
fn set_hold_key(desk: State<Desk>, name: String) -> Result<(), String> {
    desk.hold.pick(name.trim())
}

/// The window is waiting for a new hold key to be pressed, or has stopped. While it waits the key
/// in use is not held back and starts no dictation, so pressing it again is heard whole. It ends
/// by itself after twenty seconds: a window that goes away mid-wait never leaves dictation off.
#[tauri::command]
fn hearing_key(desk: State<Desk>, on: bool) {
    *desk.hold.hearing.lock().unwrap() = Instant::now() + Duration::from_secs(if on { 20 } else { 0 });
}

/// Saves the AssemblyAI key once AssemblyAI has said it takes it.
#[tauri::command]
async fn save_key(desk: State<'_, Desk>, key: String) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Paste your AssemblyAI key first.".into());
    }
    uttr_core::stt::check_key(key).await?;
    write_key(&desk.data.join("keys.json"), key).map_err(|e| e.to_string())
}

/// Other entries already in the file stay, and so does a file that is a link to one kept elsewhere.
fn write_key(path: &Path, key: &str) -> std::io::Result<()> {
    let mut keys = read(path);
    if !keys.is_object() {
        keys = json!({});
    }
    keys["assemblyai"] = json!(key);
    // A key is for its owner's eyes only: a new file is made that way, and one that was already
    // there is closed to others before the key goes into it.
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    std::io::Write::write_all(&mut file, keys.to_string().as_bytes())
}

#[tauri::command]
fn copy(text: String) -> Result<(), String> {
    arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)).map_err(|e| e.to_string())
}

/// A tab of the window, or one of the pages `system::open` knows.
#[tauri::command]
fn open(app: AppHandle, what: String) {
    match what.as_str() {
        "home" | "history" | "settings" => show_main(&app, &what),
        other => system::open(other),
    }
}

/// Opens the microphone for a moment: that is what makes the system ask to allow it.
#[tauri::command]
fn ask_microphone() {
    std::thread::spawn(|| {
        if let Ok(mic) = mic::start(|_| {}) {
            std::thread::sleep(Duration::from_millis(300));
            mic.stop();
        }
    });
}

/// The notice on the pill's window, as the app and the page both need to know it.
#[derive(Default)]
struct Notices {
    /// The latest notice, until it is dismissed: a page that was not listening yet when it was sent asks for it.
    waiting: Mutex<Option<Value>>,
    /// Where the page has drawn the card inside the window (left, top, width, height, in points), while one shows.
    card: Mutex<Option<[f64; 4]>>,
    watching: AtomicBool,
}

impl Notices {
    /// Where the card is now, read and let go of. The watch asks the window about the pointer
    /// next, and the window answers on the main thread, which is also the one that writes the
    /// card's place: holding the card across that question stops both for good.
    fn card(&self) -> Option<[f64; 4]> {
        *self.card.lock().unwrap()
    }
}

#[tauri::command]
fn waiting_notice(notices: State<Notices>) -> Option<Value> {
    notices.waiting.lock().unwrap().clone()
}

/// The page says where its card is, or that it is gone. The pill's window lets every click
/// through, except while the pointer is on the card: its buttons work, and nothing beside it,
/// under it or after it is in anyone's way.
#[tauri::command]
fn notice_card(app: AppHandle, notices: State<Notices>, card: Option<[f64; 4]>) {
    *notices.card.lock().unwrap() = card;
    if card.is_none() {
        notices.waiting.lock().unwrap().take();
        return;
    }
    if notices.watching.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let notices = app.state::<Notices>();
        let Some(pill) = app.get_webview_window("pill") else { return notices.watching.store(false, Ordering::SeqCst) };
        loop {
            let mut over = false;
            while let Some(card) = notices.card() {
                let now = pointer_over(&pill, card);
                if now != over {
                    over = now;
                    let _ = pill.set_ignore_cursor_events(!over);
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            let _ = pill.set_ignore_cursor_events(true);
            notices.watching.store(false, Ordering::SeqCst);
            // A card drawn in the moment this watch was ending is watched too.
            if notices.card.lock().unwrap().is_none() || notices.watching.swap(true, Ordering::SeqCst) {
                break;
            }
        }
    });
}

/// Whether the pointer is on the notice's card.
fn pointer_over(pill: &WebviewWindow, card: [f64; 4]) -> bool {
    let (Ok(at), Ok(corner), Ok(scale)) = (pill.cursor_position(), pill.outer_position(), pill.scale_factor()) else { return false };
    // On a Mac the pointer comes in the main screen's pixels and the window's corner in its own screen's (see pointer_screen).
    #[cfg(target_os = "macos")]
    let pointer_scale = pill.primary_monitor().ok().flatten().map_or(scale, |main| main.scale_factor());
    #[cfg(not(target_os = "macos"))]
    let pointer_scale = scale;
    within((at.x / pointer_scale - corner.x as f64 / scale, at.y / pointer_scale - corner.y as f64 / scale), card)
}

fn within(point: (f64, f64), [left, top, width, height]: [f64; 4]) -> bool {
    (left..left + width).contains(&point.0) && (top..top + height).contains(&point.1)
}

/// Brings the window up on a tab ("home", "history" or "settings"), making it if it is closed.
fn show_main(app: &AppHandle, tab: &str) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = app.emit_to("main", "tab", tab);
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    let (app, tab) = (app.clone(), tab.to_string());
    // On its own thread: a window made inside a menu or command handler can lock up on Windows.
    std::thread::spawn(move || {
        let window = WebviewWindowBuilder::new(&app, "main", WebviewUrl::App("main.html".into()))
            .title("uttr")
            .inner_size(880.0, 680.0)
            .min_inner_size(720.0, 520.0)
            .initialization_script(format!("window.uttrTab = {tab:?};"));
        // On a Mac the page runs up under the window's buttons; elsewhere the system's title bar stays.
        #[cfg(target_os = "macos")]
        let window = window.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
        if let Ok(window) = window.build() {
            let _ = window.set_focus();
        }
    });
}

/// What the menu bar and the pill show. Its calls are safe from any thread.
#[derive(Clone)]
pub struct Shell {
    tray: TrayIcon,
    status: MenuItem<Wry>,
    app: AppHandle,
    holding: Arc<AtomicBool>,
    /// Finished holds whose text has not been pasted yet.
    pending: Arc<AtomicUsize>,
}

impl Shell {
    pub fn say(&self, text: &str) {
        let _ = self.status.set_text(text);
    }

    pub fn listening(&self, on: bool) {
        let _ = if on {
            Image::from_bytes(LIVE_ICON).and_then(|icon| self.tray.set_icon(Some(icon)))
        } else {
            Image::from_bytes(REST_ICON).and_then(|icon| self.tray.set_icon_templated(Some(icon)))
        };
        if on {
            self.place_pill();
            // A new hold starts with no words on the pill.
            self.words("");
        }
        self.holding.store(on, Ordering::Relaxed);
        self.show_state();
    }

    /// A finished hold's text is on its way.
    pub fn queued(&self) {
        self.pending.fetch_add(1, Ordering::Relaxed);
        self.show_state();
    }

    /// That text was pasted, or given up on.
    pub fn delivered(&self) {
        self.pending.fetch_sub(1, Ordering::Relaxed);
        self.show_state();
    }

    /// How loud the voice is right now against the loudest it has been in this hold, 0 to 1.
    pub fn level(&self, level: f32) {
        let _ = self.app.emit_to("pill", "level", level);
    }

    /// The words heard so far in this hold.
    pub fn words(&self, text: &str) {
        let _ = self.app.emit_to("pill", "words", text);
    }

    /// Something did not work out: a card over the pill's spot says what, with one way forward
    /// when there is one (`action` is the button's label and what `open` should open).
    pub fn notice(&self, title: &str, message: &str, action: Option<(&str, &str)>) {
        self.say(title);
        self.place_pill();
        let action = action.map(|(label, what)| json!({ "label": label, "what": what }));
        let notice = json!({ "title": title, "message": message, "action": action });
        *self.app.state::<Notices>().waiting.lock().unwrap() = Some(notice.clone());
        let _ = self.app.emit_to("pill", "notice", notice);
    }

    /// The totals or the history changed: an open window reads them again.
    pub fn changed(&self) {
        let _ = self.app.emit_to("main", "changed", ());
    }

    fn show_state(&self) {
        let state = pill_state(self.holding.load(Ordering::Relaxed), self.pending.load(Ordering::Relaxed));
        let _ = self.app.emit_to("pill", "state", state);
    }

    /// Moves the pill to the bottom centre of the screen the pointer is on.
    fn place_pill(&self) {
        let Some(pill) = self.app.get_webview_window("pill") else { return };
        let Some(screen) = pointer_screen(&pill).or_else(|| pill.primary_monitor().ok().flatten()) else { return };
        let (area, scale) = (screen.work_area(), screen.scale_factor());
        let x = area.position.x as f64 + (area.size.width as f64 - PILL_WINDOW.0 * scale) / 2.0;
        let y = area.position.y as f64 + area.size.height as f64 - (PILL_WINDOW.1 + PILL_LIFT) * scale;
        // A Mac lays windows out in points, counted with the scale of the screen they are going to.
        #[cfg(target_os = "macos")]
        let _ = pill.set_position(tauri::LogicalPosition::new(x / scale, y / scale));
        #[cfg(not(target_os = "macos"))]
        let _ = pill.set_position(tauri::PhysicalPosition::new(x, y));
    }
}

/// The screen the pointer is on.
fn pointer_screen(pill: &WebviewWindow) -> Option<Monitor> {
    let at = pill.cursor_position().ok()?;
    // On a Mac the pointer is reported in the main screen's pixels while each screen is reported
    // in its own, so the lookup the window library offers misses: compare in points instead.
    #[cfg(target_os = "macos")]
    {
        let main = pill.primary_monitor().ok()??.scale_factor();
        pill.available_monitors().ok()?.into_iter().find(|screen| {
            on_screen((at.x / main, at.y / main), (screen.position().x as f64, screen.position().y as f64), (screen.size().width as f64, screen.size().height as f64), screen.scale_factor())
        })
    }
    #[cfg(not(target_os = "macos"))]
    pill.monitor_from_point(at.x, at.y).ok()?
}

/// Whether a point (in points) is on a screen whose corner and size are given in its own pixels.
#[cfg(target_os = "macos")]
fn on_screen(point: (f64, f64), corner: (f64, f64), size: (f64, f64), scale: f64) -> bool {
    let (left, top) = (corner.0 / scale, corner.1 / scale);
    (left..left + size.0 / scale).contains(&point.0) && (top..top + size.1 / scale).contains(&point.1)
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![overview, set_hold_key, hearing_key, save_key, copy, open, ask_microphone, waiting_notice, notice_card])
        .setup(|app| {
            let data = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data)?;
            // One copy only: two would each type every dictation. The lock lasts as long as the process.
            let lock = std::fs::File::create(data.join("lock"))?;
            if lock.try_lock().is_err() {
                std::process::exit(0);
            }
            std::mem::forget(lock);
            let settings = data.join("settings.json");
            let saved = read(&settings)["hold_key"].as_str().unwrap_or_default().to_string();
            // A saved key that no longer reads as one gives way to the first of the keys offered.
            let (chosen, key, chosen_label) = hold_key(&saved).or_else(|_| hold_key(HOLD_KEYS[0].0))?;
            let hold = Arc::new(Mutex::new(key));
            let hearing = Arc::new(Mutex::new(Instant::now()));

            let status = MenuItem::with_id(app, "status", "Starting…", false, None::<&str>)?;
            let line = PredefinedMenuItem::separator(app)?;
            let checks = HOLD_KEYS
                .iter()
                .map(|(name, label)| CheckMenuItem::with_id(app, format!("hold:{name}"), label, true, *name == chosen, None::<&str>))
                .collect::<Result<Vec<_>, _>>()?;
            let check_items: Vec<&dyn IsMenuItem<Wry>> = checks.iter().map(|check| check as &dyn IsMenuItem<Wry>).collect();
            let hold_menu = Submenu::with_items(app, format!("Hold key: {chosen_label}"), true, &check_items)?;
            let quit = MenuItem::with_id(app, "quit", "Quit uttr", true, None::<&str>)?;
            let open_window = MenuItem::with_id(app, "open", "Open uttr", true, None::<&str>)?;
            let copy_last = MenuItem::with_id(app, "copy_last", "Copy last dictation", true, None::<&str>)?;
            let mut items: Vec<&dyn IsMenuItem<Wry>> = vec![&status, &line, &open_window, &copy_last, &hold_menu];
            #[cfg(target_os = "macos")]
            let accessibility = MenuItem::with_id(app, "accessibility", "Open Accessibility Settings…", true, None::<&str>)?;
            #[cfg(target_os = "macos")]
            items.push(&accessibility);
            // Only once there is a repository for the feedback to go to.
            let feedback = system::feedback().map(|_| MenuItem::with_id(app, "feedback", "Send feedback…", true, None::<&str>)).transpose()?;
            items.extend(feedback.iter().map(|item| item as &dyn IsMenuItem<Wry>));
            items.push(&quit);
            let menu = Menu::with_items(app, &items)?;

            app.manage(Notices::default());
            app.manage(Desk {
                data: data.clone(),
                hold: HoldKey { key: hold.clone(), hearing: hearing.clone(), shown: Mutex::new((chosen, chosen_label)), checks, submenu: hold_menu.clone(), settings },
            });
            let tray = TrayIconBuilder::new()
                .icon_templated(Image::from_bytes(REST_ICON)?)
                .tooltip("uttr")
                .menu(&menu)
                .show_menu_on_left_click(true)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "quit" => app.exit(0),
                    "open" => show_main(app, "home"),
                    // The way back to words that were spoken with no text field in front.
                    "copy_last" => {
                        let last = read(&app.state::<Desk>().data.join("history.json"))[0]["text"].as_str().map(str::to_string);
                        if let Some(text) = last {
                            let _ = copy(text);
                        }
                    }
                    #[cfg(target_os = "macos")]
                    "accessibility" => system::open("accessibility"),
                    "feedback" => system::open("feedback"),
                    id => {
                        if id.strip_prefix("hold:").is_some_and(|name| app.state::<Desk>().hold.pick(name).is_ok()) {
                            let _ = app.emit_to("main", "changed", ());
                        }
                    }
                })
                .build(app)?;

            // The pill's window is always there, see-through and click-through: its page draws
            // nothing at rest, so showing it never takes the keyboard from the app being typed into.
            // shortcut: it does not appear over another app's full-screen space, that needs a panel-type window; add it when someone dictates there.
            let pill = WebviewWindowBuilder::new(app, "pill", WebviewUrl::App("pill.html".into()))
                .inner_size(PILL_WINDOW.0, PILL_WINDOW.1)
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .resizable(false)
                .always_on_top(true)
                .visible_on_all_workspaces(true)
                .skip_taskbar(true)
                .focused(false)
                .focusable(false)
                // A notice's button answers the first click, with no click spent on waking the window.
                .accept_first_mouse(true)
                .build()?;
            pill.set_ignore_cursor_events(true)?;

            let shell = Shell { tray, status, app: app.handle().clone(), holding: Arc::default(), pending: Arc::default() };
            shell.place_pill();
            // Not ready to dictate yet: open the window, where setup is.
            if dictation::api_key(&data).is_none() || system::accessibility() == Some(false) {
                show_main(app.handle(), "home");
            }
            std::thread::spawn(move || dictation::run(shell, data, hold, hearing));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("uttr could not start")
        .run(|app, event| match event {
            // No window is not a reason to quit: the menu bar icon is the app.
            tauri::RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
            // Opened again while it is running (from the Applications folder, say): show the window.
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => show_main(app, "home"),
            _ => {
                // Only the Mac has the event above to use this for.
                let _ = app;
            }
        });
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    #[test]
    fn the_pointer_is_matched_to_its_screen_in_points() {
        // A large screen at 2x, and a 1x screen to its right.
        let (big, side) = (((0.0, 0.0), (6016.0, 3384.0), 2.0), ((3008.0, 0.0), (1920.0, 1080.0), 1.0));
        let on = |point, screen: ((f64, f64), (f64, f64), f64)| super::on_screen(point, screen.0, screen.1, screen.2);
        assert!(on((2900.0, 1600.0), big) && !on((2900.0, 1600.0), side));
        assert!(on((3100.0, 500.0), side) && !on((3100.0, 500.0), big));
    }

    #[test]
    fn the_watch_does_not_hold_the_card_while_it_works() {
        let notices = super::Notices::default();
        *notices.card.lock().unwrap() = Some([0.0, 0.0, 1.0, 1.0]);
        let mut rounds = 0;
        while let Some(_card) = notices.card() {
            // The page moves or clears the card from the main thread in the middle of a round.
            *notices.card.try_lock().expect("the card is free inside the watch's round") = None;
            rounds += 1;
        }
        assert_eq!(rounds, 1);
    }

    #[test]
    fn only_a_pointer_on_the_card_counts() {
        let card = [32.0, 25.0, 336.0, 103.0];
        assert!(super::within((40.0, 30.0), card) && super::within((367.0, 127.0), card));
        // Beside it, under it (where the pill is), and off the window altogether.
        assert!(!super::within((10.0, 60.0), card) && !super::within((200.0, 160.0), card) && !super::within((-500.0, 60.0), card));
    }

    #[test]
    fn saving_a_key_keeps_the_other_entries_in_the_file() {
        let path = std::env::temp_dir().join(format!("uttr-keys-{}.json", std::process::id()));
        std::fs::write(&path, r#"{"other":"stays","assemblyai":"old"}"#).unwrap();
        super::write_key(&path, "new").unwrap();
        assert_eq!(super::read(&path), serde_json::json!({ "other": "stays", "assemblyai": "new" }));
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn the_pill_listens_while_held_and_works_until_every_text_is_out() {
        assert_eq!(super::pill_state(false, 0), "idle");
        assert_eq!(super::pill_state(true, 0), "listening");
        assert_eq!(super::pill_state(true, 2), "listening");
        assert_eq!(super::pill_state(false, 1), "working");
    }

    #[test]
    fn every_hold_key_offered_is_a_modifier_this_app_can_read() {
        for (name, _) in super::HOLD_KEYS.iter().chain(&[("AltRight", ""), ("Fn", ""), ("OptRight", ""), ("CmdRight", ""), ("CtrlRight", "")]) {
            assert!(super::modifiers(name).is_some(), "{name}");
        }
    }

    #[test]
    fn a_hold_key_is_one_offered_or_a_key_of_the_persons_own() {
        let (first, _) = super::HOLD_KEYS[0];
        let (name, key, label) = super::hold_key(first).unwrap();
        assert_eq!((name.as_str(), key.key, label.as_str()), (first, None, super::HOLD_KEYS[0].1));
        // A key of the person's own is saved as the page wrote it, so it reads back at the next start.
        let (name, key, label) = super::hold_key("F13").unwrap();
        assert_eq!((name.as_str(), key.key, label.as_str()), ("F13", Some(handy_keys::Key::F13), "F13"));
        assert_eq!(super::hold_key(&name).unwrap().1, key);
        // The browser's name for a right-hand key that is offered is that key.
        assert_eq!(super::hold_key("ControlRight").unwrap().0, "CtrlRight");
        // Not offered by itself, and what the default takes over from at startup.
        assert!(super::hold_key("ShiftRight").unwrap_err().starts_with("That key can't be held by itself."));
        assert!(super::hold_key("").is_err() && super::hold_key("KeyA").is_err() && super::hold_key("nothing saved").is_err());
    }
}
