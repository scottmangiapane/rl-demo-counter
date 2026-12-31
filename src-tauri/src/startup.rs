//! Starting the app when the player signs in to Windows.

use tauri::AppHandle;
use tauri_plugin_autostart::ManagerExt;
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

pub fn set(app: &AppHandle, on: bool) {
    // A dev build would register a path that disappears.
    if cfg!(debug_assertions) {
        return;
    }
    let launcher = app.autolaunch();
    let _ = if on { launcher.enable() } else { launcher.disable() };
}

/// Uninstalling removes the entry but keeps the settings, so put it back after
/// a reinstall. One that was turned off in Task Manager still exists, and is
/// left that way.
pub fn restore(app: &AppHandle) {
    let entries = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let missing = entries.is_ok_and(|e| e.get_raw_value(&app.package_info().name).is_err());
    if missing {
        set(app, true);
    }
}
