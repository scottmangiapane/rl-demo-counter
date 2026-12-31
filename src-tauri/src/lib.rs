mod accounts;
mod config;
mod game;
mod store;
mod stream;
mod tracker;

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
use store::{Position, Saved, Settings, Store};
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
/// Centre of the text above the bottom edge, and of the boost gauge from the
/// right edge, in units of game height: how the game lays out its own HUD.
const FROM_BOTTOM: f64 = 0.041;
const GAUGE: f64 = 0.1956;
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
    config: Option<config::Outcome>,
    /// Config was fixed while the game was open; it only reads it at launch.
    restart_game: bool,
    preview_until: Option<Instant>,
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
    }

    fn visible(&self) -> bool {
        if self.preview_until.is_some_and(|t| Instant::now() < t) {
            return true;
        }
        let wanted = if self.tracker.in_match() { self.settings.show_in_match } else { self.settings.show_between };
        self.setup_done && wanted && self.game.rect.is_some() && !self.game.exclusive
    }

    fn view(&self) -> Value {
        let private = self.settings.include_private;
        let t = &self.tracker;
        let live = if t.in_match() { t.current_entry().map(|e| e.id) } else { None };
        serde_json::to_value(View {
            total: t.ledger.total(private) + u64::from(t.pending(private)),
            pending: t.pending(private),
            in_match: t.in_match(),
            visible: self.visible(),
            setup_done: self.setup_done,
            settings: &self.settings,
            connected: self.connected,
            game_running: self.game.running,
            exclusive: self.game.exclusive,
            config_found: self.config.as_ref().map(|c| c.found),
            config_error: self.config.as_ref().and_then(|c| c.error.as_deref()),
            save_error: self.save_error.as_deref(),
            restart_game: self.restart_game,
            player_name: t.ledger.player_name.as_deref(),
            unidentified: &t.unidentified,
            matches: t
                .ledger
                .entries
                .iter()
                .rev()
                .take(30)
                .map(|e| MatchView { entry: e, counted: e.counted(private), live: Some(e.id) == live })
                .collect(),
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
    s.save();
}

// ---------- Overlay ---------------------------------------------------------

fn run_overlay(app: AppHandle, shared: Shared) {
    let overlay = app.get_webview_window("overlay").expect("overlay window exists");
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
            let target = rect.filter(|_| s.visible()).map(|r| overlay_rect(r, s.settings.position, s.settings.scale));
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

fn overlay_rect(game: Rect, position: Position, scale: f64) -> Rect {
    let unit = f64::from(game.h);
    let (w, h) = (BOX.0 * unit * scale, BOX.1 * unit * scale);
    let cx = match position {
        Position::UnderBoost => f64::from(game.w) - GAUGE * unit,
        Position::BottomCenter => f64::from(game.w) / 2.0,
        Position::BottomLeft => GAUGE * unit,
    };
    let cy = unit - FROM_BOTTOM * unit;
    Rect {
        x: game.x + (cx - w / 2.0).round() as i32,
        y: game.y + (cy - h / 2.0).round() as i32,
        w: w.round() as i32,
        h: h.round() as i32,
    }
}

// ---------- Commands --------------------------------------------------------

#[tauri::command]
fn get_state(shared: State<Shared>) -> Value {
    shared.lock().view()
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
fn set_settings(app: AppHandle, shared: State<Shared>, settings: Settings) {
    let mut s = shared.lock();
    let old = std::mem::replace(&mut s.settings, settings);
    s.settings.opacity = s.settings.opacity.clamp(0.2, 1.0);
    s.settings.scale = s.settings.scale.clamp(0.6, 2.5);
    let look = |s: &Settings| (s.position, s.opacity, s.scale);
    if look(&s.settings) != look(&old) {
        s.preview_until = Some(Instant::now() + PREVIEW);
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
                config: None,
                restart_game: false,
                preview_until: None,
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

    fn centre(game: Rect, position: Position, scale: f64) -> (i32, i32) {
        let r = overlay_rect(game, position, scale);
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    #[test]
    fn same_place_at_every_resolution() {
        let hd = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        let uhd = Rect { x: 0, y: 0, w: 3840, h: 2160 };
        for p in [Position::UnderBoost, Position::BottomCenter, Position::BottomLeft] {
            let (a, b) = (centre(hd, p, 1.0), centre(uhd, p, 1.0));
            assert!((a.0 * 2 - b.0).abs() <= 2 && (a.1 * 2 - b.1).abs() <= 2);
            // Resizing grows it in place.
            let c = centre(hd, p, 2.5);
            assert!((a.0 - c.0).abs() <= 1 && (a.1 - c.1).abs() <= 1);
        }
    }

    #[test]
    fn follows_the_right_edge_on_ultrawide_and_second_monitors() {
        let (x, _) = centre(Rect { x: -3440, y: 40, w: 3440, h: 1440 }, Position::UnderBoost, 1.0);
        assert_eq!(x, -((GAUGE * 1440.0).round() as i32));
    }
}
