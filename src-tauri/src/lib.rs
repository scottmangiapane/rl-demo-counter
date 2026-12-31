mod accounts;
mod config;
mod game;
mod store;
mod stream;
mod tracker;
mod window;

use game::{Probe, Rect};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use store::{Position, Saved, Settings, Spot, Store};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    webview::PageLoadEvent,
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_window_state::{AppHandleExt, StateFlags};
use tracker::{Entry, PlayerRef, Tracker};

/// Overlay window size in units of game height. Bigger than the text so the
/// glow fits; clicks pass straight through it.
const BOX: (f64, f64) = (0.40, 0.13);
/// Space in the window beside left or right aligned text, for its glow. The
/// overlay page has the same number.
const PAD: f64 = 0.03;
/// Gap between the text and the side of the screen, and from its centre to the
/// top or bottom, in units of game height.
const SIDE: f64 = 0.025;
const EDGE: f64 = 0.034;
/// Centre of the boost gauge from the right edge, measured in game.
const GAUGE: f64 = 0.1574;
/// Matches sent to the window at a time.
const PAGE: usize = 50;
/// How long a changed overlay setting is shown when the game isn't in front.
const PREVIEW: Duration = Duration::from_secs(3);
const OFFSCREEN: i32 = -30_000;
/// What the settings window keeps between runs.
const REMEMBERED: StateFlags = StateFlags::SIZE.union(StateFlags::POSITION).union(StateFlags::MAXIMIZED);
const LOG_LIMIT: u64 = 5 * 1024 * 1024;

struct Inner {
    tracker: Tracker,
    settings: Settings,
    setup_done: bool,
    store: Store,
    save_error: Option<String>,
    connected: bool,
    game: Probe,
    /// The game was last seen in exclusive fullscreen. Outlives switching away
    /// from it, which is the only time the warning can be read.
    fullscreen: bool,
    config: Option<config::Outcome>,
    /// Config was fixed while the game was open; it only reads it at launch.
    restart_game: bool,
    /// A spot just changed in settings, shown for a moment to see it.
    preview: Option<(Spot, Instant)>,
    last_rect: Option<Rect>,
    log_dir: PathBuf,
}

#[derive(Clone)]
struct Shared(Arc<Mutex<Inner>>);

/// Everything the two windows draw.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct View<'a> {
    total: u64,
    pending: u32,
    in_match: bool,
    visible: bool,
    align: &'static str,
    setup_done: bool,
    settings: &'a Settings,
    connected: bool,
    game_running: bool,
    exclusive: bool,
    config_found: Option<bool>,
    config_error: Option<&'a str>,
    save_error: Option<&'a str>,
    restart_game: bool,
    player_name: Option<&'a str>,
    unidentified: &'a [PlayerRef],
    /// The newest ones. The window asks for older ones as it scrolls.
    matches: Vec<MatchView<'a>>,
}

#[derive(Serialize)]
struct MatchView<'a> {
    #[serde(flatten)]
    entry: &'a Entry,
    counted: bool,
    live: bool,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Inner {
    fn save(&mut self) {
        let saved = Saved {
            setup_done: self.setup_done,
            settings: self.settings.clone(),
            ledger: self.tracker.ledger.clone(),
        };
        self.save_error = self.store.save(&saved).err().map(|e| e.to_string());
        // Tried again with the next message if it failed.
        self.tracker.changed = self.save_error.is_some();
    }

    fn previewed(&self) -> Option<Spot> {
        self.preview.filter(|(_, until)| Instant::now() < *until).map(|(spot, _)| spot)
    }

    fn spot(&self) -> Spot {
        self.previewed().unwrap_or(if self.tracker.in_match() { self.settings.in_match } else { self.settings.between })
    }

    fn matches(&self, before: u64) -> Vec<MatchView<'_>> {
        let t = &self.tracker;
        let live = if t.in_match() { t.current_entry().map(|e| e.id) } else { None };
        let older = t.ledger.entries.iter().rev().skip_while(|e| e.id >= before).take(PAGE);
        older.map(|e| MatchView { entry: e, counted: e.counted(), live: Some(e.id) == live }).collect()
    }

    fn visible(&self) -> bool {
        if self.previewed().is_some() {
            return true;
        }
        let wanted = if self.tracker.in_match() { self.settings.show_in_match } else { self.settings.show_between };
        self.setup_done && wanted && self.game.rect.is_some() && !self.game.exclusive
    }

    fn view(&self) -> Value {
        let t = &self.tracker;
        serde_json::to_value(View {
            total: t.ledger.total() + u64::from(t.pending()),
            pending: t.pending(),
            in_match: t.in_match(),
            visible: self.visible(),
            align: align(self.spot().position),
            setup_done: self.setup_done,
            settings: &self.settings,
            connected: self.connected,
            game_running: self.game.running,
            exclusive: self.fullscreen,
            config_found: self.config.as_ref().map(|c| c.found),
            config_error: self.config.as_ref().and_then(|c| c.error.as_deref()),
            save_error: self.save_error.as_deref(),
            restart_game: self.restart_game,
            player_name: t.ledger.player_name.as_deref(),
            unidentified: &t.unidentified,
            matches: self.matches(u64::MAX),
        })
        .expect("view serializes")
    }

    /// A small trail for working out why a count is off. Holds no names or
    /// ids of other players.
    fn log(&self, event: &str, detail: Value) {
        let path = self.log_dir.join("events.jsonl");
        if fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT) {
            let _ = fs::rename(&path, self.log_dir.join("events.old.jsonl"));
        }
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{}", json!({ "t": now(), "event": event, "detail": detail }));
        }
    }
}

// ---------- Stats API -------------------------------------------------------

fn run_api(shared: Shared) {
    loop {
        // The override lets the simulator run while the real game has the port.
        let port = std::env::var("RL_DEMO_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or_else(|| shared.lock().config.as_ref().map_or(config::DEFAULT_PORT, |c| c.port));
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        if let Ok(socket) = TcpStream::connect_timeout(&address, Duration::from_secs(1)) {
            {
                let mut s = shared.lock();
                s.connected = true;
                s.restart_game = false;
                s.log("connected", json!({ "port": port }));
            }
            listen(socket, &shared);
            let mut s = shared.lock();
            s.connected = false;
            s.tracker.disconnected();
            s.save();
            s.log("disconnected", Value::Null);
        }
        thread::sleep(Duration::from_secs(2));
    }
}

fn listen(mut socket: TcpStream, shared: &Shared) {
    let _ = socket.set_read_timeout(Some(Duration::from_secs(1)));
    let accounts = accounts::local();
    let mut framer = stream::Framer::default();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        match socket.read(&mut chunk) {
            Ok(0) => return,
            Ok(n) => {
                for (event, data) in framer.push(&chunk[..n]) {
                    on_message(shared, &event, &data, &accounts);
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                // Quitting the game doesn't always close the socket.
                if cfg!(windows) && !shared.lock().game.running {
                    return;
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

fn on_message(shared: &Shared, event: &str, data: &Value, accounts: &[String]) {
    let mut s = shared.lock();
    let before = s.tracker.current_entry().cloned();
    let known = s.tracker.unidentified.len();
    s.tracker.handle(event, data, now(), accounts);
    if known == 0 && !s.tracker.unidentified.is_empty() {
        s.log("player not identified", json!({ "players": s.tracker.unidentified.len(), "accounts": accounts }));
    }
    let after = s.tracker.current_entry().cloned();
    if before != after {
        s.log("match", json!(after));
    }
    match event {
        "UpdateState" | "BallHit" | "ClockUpdatedSeconds" | "BoostPickup" | "CrossbarHit" => {}
        "StatfeedEvent" => {
            // Kept to learn how exterminations are reported.
            let mine = data["MainTarget"]["Name"].as_str() == s.tracker.ledger.player_name.as_deref();
            if mine {
                s.log(event, json!({ "guid": data["MatchGuid"], "name": data["EventName"] }));
            }
        }
        _ => s.log(event, json!({ "guid": data["MatchGuid"], "winner": data["WinnerTeamNum"] })),
    }
    if s.tracker.changed {
        s.save();
    }
}

// ---------- Overlay ---------------------------------------------------------

fn run_overlay(app: AppHandle, shared: Shared) {
    let overlay = app.get_webview_window("overlay").expect("overlay window exists");
    #[cfg(windows)]
    let handle = overlay.hwnd().ok();
    let mut last_view = Value::Null;
    let mut placed: Option<Rect> = None;
    let mut hidden_at: Option<Instant> = None;
    let mut config_checked: Option<Instant> = None;
    loop {
        let probe = game::probe();
        // Window queries wait on the main thread, so never make them while
        // holding the lock: a command there may be waiting for it.
        let monitor = monitor_rect(&overlay);
        let (view, target) = {
            let mut s = shared.lock();
            let stopped = s.game.running && !probe.running;
            if probe != s.game {
                s.log(
                    "game window",
                    json!({
                        "running": probe.running,
                        "inFront": probe.rect.is_some(),
                        "exclusive": probe.exclusive,
                        "size": probe.rect.map(|r| [r.w, r.h]),
                    }),
                );
            }
            if probe.rect.is_some() || !probe.running {
                s.fullscreen = probe.exclusive;
            }
            s.game = probe;
            s.last_rect = probe.rect.or(s.last_rect);
            s.tracker.expire(now());
            if stopped {
                s.restart_game = false;
            }
            // Right after the game closes is the best moment to undo an
            // update's reset, before the next launch.
            let due = config_checked.is_none_or(|t| t.elapsed() > Duration::from_secs(30));
            if s.setup_done && (stopped || config_checked.is_none() || (due && !probe.running)) {
                let outcome = config::ensure_enabled();
                if outcome.changed {
                    s.restart_game = probe.running;
                    s.log("config", json!({ "enabled": true, "error": outcome.error }));
                }
                s.config = Some(outcome);
                config_checked = Some(Instant::now());
            }
            let rect = s.last_rect.or(monitor);
            let target = rect.filter(|_| s.visible()).map(|r| overlay_rect(r, s.spot(), s.settings.scale));
            (s.view(), target)
        };

        match target {
            Some(r) if placed != Some(r) => {
                let _ = overlay.set_size(PhysicalSize::new(r.w as u32, r.h as u32));
                let _ = overlay.set_position(PhysicalPosition::new(r.x, r.y));
                let _ = overlay.set_always_on_top(true);
                placed = Some(r);
                hidden_at = None;
            }
            Some(_) => hidden_at = None,
            // Fade first, then get out of the way entirely so the game isn't
            // composited with an invisible window on top of it.
            None if placed.is_some() => {
                let t = *hidden_at.get_or_insert_with(Instant::now);
                if t.elapsed() > Duration::from_millis(400) {
                    let _ = overlay.set_position(PhysicalPosition::new(OFFSCREEN, OFFSCREEN));
                    placed = None;
                    hidden_at = None;
                }
            }
            None => {}
        }
        #[cfg(windows)]
        if placed.is_some() && target.is_some() && probe.rect.is_some() {
            if let Some(handle) = &handle {
                if window::keep_above(handle.0, window::in_front()) {
                    shared.lock().log("overlay raised", Value::Null);
                }
            }
        }
        if view != last_view {
            let _ = app.emit("state", &view);
            last_view = view;
        }
        thread::sleep(Duration::from_millis(150));
    }
}

fn monitor_rect(window: &WebviewWindow) -> Option<Rect> {
    let m = window.primary_monitor().ok()??;
    Some(Rect { x: m.position().x, y: m.position().y, w: m.size().width as i32, h: m.size().height as i32 })
}

/// Which side of its window the overlay's text sits against.
fn align(position: Position) -> &'static str {
    use Position::*;
    match position {
        TopLeft | MiddleLeft | BottomLeft => "left",
        TopRight | MiddleRight | BottomRight => "right",
        UnderBoost | TopCenter | BottomCenter => "center",
    }
}

fn overlay_rect(game: Rect, spot: Spot, scale: f64) -> Rect {
    use Position::*;
    let (gw, gh) = (f64::from(game.w), f64::from(game.h));
    let (w, h) = (BOX.0 * gh * scale, BOX.1 * gh * scale);
    let (side, pad) = (SIDE * gh, PAD * gh * scale);
    let x = match (spot.position, align(spot.position)) {
        (UnderBoost, _) => gw - GAUGE * gh - w / 2.0,
        (_, "left") => side - pad,
        (_, "right") => gw - side + pad - w,
        _ => (gw - w) / 2.0,
    };
    let cy = match spot.position {
        TopLeft | TopCenter | TopRight => EDGE * gh,
        MiddleLeft | MiddleRight => gh / 2.0,
        UnderBoost | BottomLeft | BottomCenter | BottomRight => gh - EDGE * gh,
    };
    Rect {
        x: game.x + (x + gw * spot.x / 100.0).round() as i32,
        y: game.y + (cy - h / 2.0 + gh * spot.y / 100.0).round() as i32,
        w: w.round() as i32,
        h: h.round() as i32,
    }
}

// ---------- Commands --------------------------------------------------------

#[tauri::command]
fn get_state(shared: State<Shared>) -> Value {
    shared.lock().view()
}

/// The page of matches older than the one given.
#[tauri::command]
fn older_matches(shared: State<Shared>, before: u64) -> Value {
    json!(shared.lock().matches(before))
}

#[tauri::command]
fn set_total(app: AppHandle, shared: State<Shared>, total: u64) {
    let mut s = shared.lock();
    s.tracker.set_total(total);
    let first = !std::mem::replace(&mut s.setup_done, true);
    s.log("total set", json!(total));
    s.save();
    let start = s.settings.start_at_login;
    drop(s);
    if first {
        apply_autostart(&app, start);
    }
}

#[tauri::command]
fn set_settings(app: AppHandle, shared: State<Shared>, mut settings: Settings) {
    for spot in [&mut settings.in_match, &mut settings.between] {
        spot.x = spot.x.clamp(-100.0, 100.0);
        spot.y = spot.y.clamp(-100.0, 100.0);
    }
    let mut s = shared.lock();
    let old = std::mem::replace(&mut s.settings, settings);
    s.settings.opacity = s.settings.opacity.clamp(0.2, 1.0);
    s.settings.scale = s.settings.scale.clamp(0.6, 2.5);
    let new = &s.settings;
    let changed = if new.in_match != old.in_match {
        Some(new.in_match)
    } else if new.between != old.between {
        Some(new.between)
    } else if (new.opacity, new.scale) != (old.opacity, old.scale) {
        Some(s.spot())
    } else {
        None
    };
    if let Some(spot) = changed {
        s.preview = Some((spot, Instant::now() + PREVIEW));
    }
    let start = s.settings.start_at_login;
    s.save();
    drop(s);
    if start != old.start_at_login {
        apply_autostart(&app, start);
    }
}

#[tauri::command]
fn set_player(shared: State<Shared>, id: Option<String>) {
    let mut s = shared.lock();
    let player = id.and_then(|id| s.tracker.unidentified.iter().find(|p| p.id == id).cloned());
    s.tracker.set_player(player);
    s.save();
}

#[tauri::command]
fn set_counted(shared: State<Shared>, id: u64, counted: bool) {
    let mut s = shared.lock();
    s.tracker.set_counted(id, counted);
    s.save();
}

fn apply_autostart(app: &AppHandle, on: bool) {
    // A dev build would register a path that disappears.
    if cfg!(debug_assertions) {
        return;
    }
    let launcher = app.autolaunch();
    let _ = if on { launcher.enable() } else { launcher.disable() };
}

// ---------- App -------------------------------------------------------------

fn show_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn build_windows(app: &tauri::App, show: bool) -> tauri::Result<()> {
    let settings = WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("index.html".into()))
        .title("RL Demo Count")
        .inner_size(420.0, 730.0)
        .min_inner_size(360.0, 480.0)
        .center()
        .visible(false)
        // Shown once drawn, so it doesn't open as a blank white box.
        .on_page_load(move |w, e| {
            if show && e.event() == PageLoadEvent::Finished {
                let _ = w.show();
                let _ = w.set_focus();
            }
        })
        .build()?;
    #[cfg(windows)]
    window::set_large_icon(settings.hwnd()?.0);
    let window = settings.clone();
    settings.on_window_event(move |e| {
        if let WindowEvent::CloseRequested { api, .. } = e {
            // Counting continues in the tray.
            api.prevent_close();
            let _ = window.app_handle().save_window_state(REMEMBERED);
            let _ = window.hide();
        }
    });

    // Never hidden after this: showing a window can steal focus from the
    // game, so it is parked off screen instead.
    let overlay = WebviewWindowBuilder::new(app, "overlay", WebviewUrl::App("overlay.html".into()))
        .title("RL Demo Count overlay")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .focusable(false)
        .position(f64::from(OFFSCREEN), f64::from(OFFSCREEN))
        .build()?;
    overlay.set_ignore_cursor_events(true)
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Settings", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit (stops counting)", true, None::<&str>)?;
    TrayIconBuilder::new()
        .icon(app.default_window_icon().expect("bundled icon").clone())
        .tooltip("RL Demo Count")
        .menu(&Menu::with_items(app, &[&open, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "open" => show_settings(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_settings(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_settings(app)))
        .plugin(tauri_plugin_autostart::init(Default::default(), Some(vec!["--hidden"])))
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(REMEMBERED)
                .with_denylist(&["overlay"])
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            get_state,
            older_matches,
            set_total,
            set_settings,
            set_player,
            set_counted
        ])
        .setup(|app| {
            let dir = match std::env::var_os("RL_DEMO_DATA") {
                Some(d) => d.into(),
                None => app.path().app_data_dir()?,
            };
            fs::create_dir_all(&dir)?;
            let (store, saved) = Store::open(&dir);
            let show = !saved.setup_done || !std::env::args().any(|a| a == "--hidden");
            let shared = Shared(Arc::new(Mutex::new(Inner {
                tracker: Tracker::new(saved.ledger),
                settings: saved.settings,
                setup_done: saved.setup_done,
                store,
                save_error: None,
                connected: false,
                game: Probe::default(),
                fullscreen: false,
                config: None,
                restart_game: false,
                preview: None,
                last_rect: None,
                log_dir: dir,
            })));
            app.manage(shared.clone());
            build_windows(app, show)?;
            build_tray(app)?;
            let api = shared.clone();
            thread::spawn(move || run_api(api));
            let handle = app.handle().clone();
            thread::spawn(move || run_overlay(handle, shared));
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("app runs");
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: Rect = Rect { x: 0, y: 0, w: 1920, h: 1080 };

    fn at(position: Position) -> Spot {
        Spot { position, ..Default::default() }
    }

    fn centre(game: Rect, spot: Spot, scale: f64) -> (i32, i32) {
        let r = overlay_rect(game, spot, scale);
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    #[test]
    fn same_place_at_every_resolution() {
        let uhd = Rect { w: 3840, h: 2160, ..HD };
        use Position::*;
        for p in [UnderBoost, TopLeft, TopCenter, TopRight, MiddleLeft, MiddleRight, BottomLeft, BottomCenter, BottomRight] {
            let (a, b) = (centre(HD, at(p), 1.0), centre(uhd, at(p), 1.0));
            assert!((a.0 * 2 - b.0).abs() <= 2 && (a.1 * 2 - b.1).abs() <= 2, "{p:?}");
        }
    }

    #[test]
    fn left_and_right_mirror_each_other() {
        use Position::*;
        for (l, r) in [(TopLeft, TopRight), (MiddleLeft, MiddleRight), (BottomLeft, BottomRight)] {
            for scale in [0.6, 1.0, 2.5] {
                let (a, b) = (overlay_rect(HD, at(l), scale), overlay_rect(HD, at(r), scale));
                assert!((a.x - (HD.w - b.x - b.w)).abs() <= 1 && a.y == b.y);
            }
        }
    }

    #[test]
    fn boost_position_is_centred_on_the_gauge() {
        // The gauge's centre in a 4K screenshot is 340 pixels from the right.
        let (x, _) = centre(Rect { w: 3840, h: 2160, ..HD }, at(Position::UnderBoost), 1.0);
        assert!((x - 3500).abs() <= 1, "{x}");
        let (x, _) = centre(Rect { x: -3440, y: 40, w: 3440, h: 1440 }, at(Position::UnderBoost), 1.0);
        assert!((x + 227).abs() <= 1, "{x}");
    }

    #[test]
    fn offsets_are_percentages_of_the_screen() {
        let plain = centre(HD, at(Position::TopLeft), 1.0);
        let moved = centre(HD, Spot { x: 10.0, y: -5.0, ..at(Position::TopLeft) }, 1.0);
        assert_eq!((moved.0 - plain.0, moved.1 - plain.1), (192, -54));
    }
}
