//! What the app knows right now, shared by its threads, and the view of it
//! that both windows draw.

use crate::{
    config,
    game::{Probe, Rect},
    overlay,
    store::{Placement, Saved, Settings, Store},
    tracker::{Entry, PlayerRef, Tracker},
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Matches sent to the window at a time.
const PAGE: usize = 50;
/// How long a changed overlay setting is shown when the game isn't in front.
const PREVIEW: Duration = Duration::from_secs(3);
const CONFIG_CHECK: Duration = Duration::from_secs(30);
const LOG_LIMIT: u64 = 5 * 1024 * 1024;

#[derive(Clone)]
pub struct Shared(Arc<Mutex<Core>>);

impl Shared {
    pub fn open(dir: PathBuf) -> Self {
        let (store, saved) = Store::open(&dir);
        Self(Arc::new(Mutex::new(Core {
            tracker: Tracker::new(saved.ledger),
            settings: saved.settings,
            setup_done: saved.setup_done,
            store,
            dir,
            save_error: None,
            connected: false,
            game: Probe::default(),
            game_rect: None,
            fullscreen: false,
            config: None,
            config_checked: None,
            restart_game: false,
            preview: None,
        })))
    }

    pub fn lock(&self) -> MutexGuard<'_, Core> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Core {
    pub tracker: Tracker,
    pub settings: Settings,
    /// False until the player has entered their starting count.
    pub setup_done: bool,
    pub connected: bool,
    pub game: Probe,
    pub config: Option<config::Outcome>,
    /// Config was fixed while the game was open; it only reads it at launch.
    pub restart_game: bool,
    store: Store,
    dir: PathBuf,
    save_error: Option<String>,
    /// Where the game was last seen in front.
    game_rect: Option<Rect>,
    /// The game was last seen in exclusive fullscreen. Outlives switching away
    /// from it, which is the only time the warning can be read.
    fullscreen: bool,
    config_checked: Option<Instant>,
    /// A placement just changed in settings, shown for a moment to see it.
    preview: Option<(Placement, Instant)>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct View<'a> {
    total: u64,
    pending: u32,
    in_match: bool,
    visible: bool,
    align: overlay::Align,
    setup_done: bool,
    settings: &'a Settings,
    connected: bool,
    game_running: bool,
    fullscreen: bool,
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
pub struct MatchView<'a> {
    #[serde(flatten)]
    entry: &'a Entry,
    counted: bool,
    live: bool,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Core {
    pub fn save(&mut self) {
        let saved =
            Saved { setup_done: self.setup_done, settings: self.settings.clone(), ledger: self.tracker.ledger.clone() };
        self.save_error = self.store.save(&saved).err().map(|e| e.to_string());
        // Tried again with the next message if it failed.
        self.tracker.changed = self.save_error.is_some();
    }

    pub fn change_settings(&mut self, settings: Settings) {
        let old = std::mem::replace(&mut self.settings, settings.clamped());
        let new = &self.settings;
        let show = if new.in_match != old.in_match {
            Some(new.in_match)
        } else if new.between != old.between {
            Some(new.between)
        } else if (new.opacity, new.scale) != (old.opacity, old.scale) {
            Some(self.placement())
        } else {
            None
        };
        if let Some(placement) = show.filter(|p| p.show) {
            self.preview = Some((placement, Instant::now() + PREVIEW));
        }
        self.save();
    }

    /// Takes in a fresh look at the game's window and process.
    pub fn observe(&mut self, probe: Probe) {
        if probe != self.game {
            self.log(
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
            self.fullscreen = probe.exclusive;
        }
        let closed = self.game.running && !probe.running;
        if closed {
            self.restart_game = false;
        }
        self.game = probe;
        self.game_rect = probe.rect.or(self.game_rect);
        self.tracker.expire(now());

        // Right after the game closes is the best moment to undo an update's
        // reset, before the next launch.
        let due = self.config_checked.is_none_or(|t| !probe.running && t.elapsed() > CONFIG_CHECK);
        if self.setup_done && (closed || due) {
            let outcome = config::ensure_enabled();
            if outcome.changed {
                self.restart_game = probe.running;
                self.log("config", json!({ "enabled": true, "error": outcome.error }));
            }
            self.config = Some(outcome);
            self.config_checked = Some(Instant::now());
        }
    }

    fn previewed(&self) -> Option<Placement> {
        self.preview.filter(|(_, until)| Instant::now() < *until).map(|(placement, _)| placement)
    }

    fn placement(&self) -> Placement {
        self.previewed().unwrap_or(if self.tracker.in_match() { self.settings.in_match } else { self.settings.between })
    }

    fn visible(&self) -> bool {
        let playing = self.setup_done && self.game.rect.is_some() && !self.game.exclusive;
        self.previewed().is_some() || (playing && self.placement().show)
    }

    /// Where the overlay belongs, or nothing if it shouldn't be seen.
    pub fn overlay_rect(&self, monitor: Option<Rect>) -> Option<Rect> {
        let area = self.game_rect.or(monitor).filter(|_| self.visible())?;
        Some(overlay::rect(area, self.placement(), self.settings.scale))
    }

    pub fn matches(&self, before: u64) -> Vec<MatchView<'_>> {
        let tracker = &self.tracker;
        let live = tracker.current_entry().filter(|_| tracker.in_match()).map(|e| e.id);
        let older = tracker.ledger.entries.iter().rev().skip_while(|e| e.id >= before).take(PAGE);
        older.map(|e| MatchView { entry: e, counted: e.counted(), live: Some(e.id) == live }).collect()
    }

    pub fn view(&self) -> Value {
        let tracker = &self.tracker;
        json!(View {
            total: tracker.ledger.total() + u64::from(tracker.pending()),
            pending: tracker.pending(),
            in_match: tracker.in_match(),
            visible: self.visible(),
            align: self.placement().position.into(),
            setup_done: self.setup_done,
            settings: &self.settings,
            connected: self.connected,
            game_running: self.game.running,
            fullscreen: self.fullscreen,
            config_found: self.config.as_ref().map(|c| c.found),
            config_error: self.config.as_ref().and_then(|c| c.error.as_deref()),
            save_error: self.save_error.as_deref(),
            restart_game: self.restart_game,
            player_name: tracker.ledger.player_name.as_deref(),
            unidentified: &tracker.unidentified,
            matches: self.matches(u64::MAX),
        })
    }

    /// A small trail for working out why a count is off. Holds no names or
    /// ids of other players.
    pub fn log(&self, event: &str, detail: Value) {
        let path = self.dir.join("events.jsonl");
        if fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT) {
            let _ = fs::rename(&path, self.dir.join("events.old.jsonl"));
        }
        if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{}", json!({ "t": now(), "event": event, "detail": detail }));
        }
    }
}
