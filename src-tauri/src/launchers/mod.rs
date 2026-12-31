//! What Steam and Epic know: who is signed in, and where the game is.

mod epic;
mod steam;

use std::path::PathBuf;
use winreg::{enums::HKEY_CURRENT_USER, types::FromRegValue, RegKey};

/// Accounts used on this PC, as the `Platform|Id|` that starts the Stats API's
/// `PrimaryId`. Used to learn which player is you.
pub fn accounts() -> Vec<String> {
    let steam = steam::account().map(|id| format!("Steam|{id}|"));
    steam.into_iter().chain(epic::accounts().into_iter().map(|id| format!("Epic|{id}|"))).collect()
}

/// Folders Rocket League may be installed in. They might not exist.
pub fn installs() -> Vec<PathBuf> {
    [steam::installs(), epic::installs()].concat()
}

fn registry<T: FromRegValue>(key: &str, name: &str) -> Option<T> {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(key).ok()?.get_value(name).ok()
}
