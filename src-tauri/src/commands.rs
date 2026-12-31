//! What the settings window can ask for.

use crate::{state::Shared, store::Settings};
use serde_json::{json, Value};
use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt;

#[tauri::command]
pub fn get_state(shared: State<Shared>) -> Value {
    shared.lock().view()
}

/// The page of matches older than the one given.
#[tauri::command]
pub fn older_matches(shared: State<Shared>, before: u64) -> Value {
    json!(shared.lock().matches(before))
}

#[tauri::command]
pub fn set_total(app: AppHandle, shared: State<Shared>, total: u64) {
    let mut core = shared.lock();
    core.tracker.set_total(total);
    let first = !std::mem::replace(&mut core.setup_done, true);
    core.log("total set", json!(total));
    core.save();
    let start = core.settings.start_at_login;
    drop(core);
    if first {
        start_at_login(&app, start);
    }
}

#[tauri::command]
pub fn set_settings(app: AppHandle, shared: State<Shared>, settings: Settings) {
    let mut core = shared.lock();
    let before = core.settings.start_at_login;
    core.change_settings(settings);
    let start = core.settings.start_at_login;
    drop(core);
    if start != before {
        start_at_login(&app, start);
    }
}

#[tauri::command]
pub fn set_player(shared: State<Shared>, id: Option<String>) {
    let mut core = shared.lock();
    let player = id.and_then(|id| core.tracker.unidentified.iter().find(|p| p.id == id).cloned());
    core.tracker.set_player(player);
    core.save();
}

#[tauri::command]
pub fn set_counted(shared: State<Shared>, id: u64, counted: bool) {
    let mut core = shared.lock();
    core.tracker.set_counted(id, counted);
    core.save();
}

fn start_at_login(app: &AppHandle, on: bool) {
    // A dev build would register a path that disappears.
    if cfg!(debug_assertions) {
        return;
    }
    let launcher = app.autolaunch();
    let _ = if on { launcher.enable() } else { launcher.disable() };
}
