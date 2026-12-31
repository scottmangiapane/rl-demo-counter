//! Epic has two launchers in use: the original, and the 2026 rewrite that
//! keeps its files in `EGL2`.

use super::registry;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Folder under `%LOCALAPPDATA%`.
const EGL2: &str = "com.epicgames.eglv2";
/// Rocket League's name in Epic's catalog.
const APP: &str = "Sugar";

pub fn accounts() -> Vec<String> {
    let mut found = dirs::data_local_dir().map(|d| accounts_in(&d)).unwrap_or_default();
    let current = registry::<String>(r"Software\Epic Games\Unreal Engine\Identifiers", "AccountId");
    found.extend(current.and_then(|id| account_id(&id)));
    found.sort();
    found.dedup();
    found
}

/// Read from file and folder names only. The original keeps an
/// `<account id>.dat` for each account, the rewrite a cache folder.
fn accounts_in(local_app_data: &Path) -> Vec<String> {
    let names = |folder: PathBuf| {
        let files = fs::read_dir(folder).into_iter().flatten().flatten();
        files.filter_map(|f| f.file_name().into_string().ok())
    };
    let old = names(local_app_data.join(r"EpicGamesLauncher\Saved\Data"));
    let new = names(local_app_data.join(EGL2).join(r"cache\prod\account"));
    old.filter_map(|name| account_id(name.strip_suffix(".dat")?))
        .chain(new.filter_map(|name| account_id(&name)))
        .collect()
}

fn account_id(id: &str) -> Option<String> {
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| id.to_ascii_lowercase())
}

pub fn installs() -> Vec<PathBuf> {
    let program_data = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_default();
    let manifests = fs::read_dir(program_data.join(r"Epic\EpicGamesLauncher\Data\Manifests"));
    let old = manifests.into_iter().flatten().flatten().filter_map(|file| {
        let manifest: Value = serde_json::from_slice(&fs::read(file.path()).ok()?).ok()?;
        (manifest["AppName"] == APP).then(|| manifest["InstallLocation"].as_str().map(PathBuf::from))?
    });
    let log = dirs::data_local_dir().and_then(|d| fs::read_to_string(d.join(EGL2).join("installations.jsonl")).ok());
    old.chain(installs_in(&log.unwrap_or_default())).collect()
}

/// Reads the rewrite's `installations.jsonl`: one install per line, the last
/// line about an install being the true one. Unfinished downloads are skipped,
/// because changing a file the launcher is still writing could break them.
fn installs_in(log: &str) -> Vec<PathBuf> {
    let mut latest = BTreeMap::new();
    for install in log.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()) {
        if install["artifactId"] == APP {
            latest.insert(install["installationId"].to_string(), install);
        }
    }
    latest.values().filter(|i| i["complete"] == true).filter_map(|i| i["dir"].as_str().map(PathBuf::from)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_accounts_from_both_launchers() {
        let (a, b) = ("0123456789abcdef0123456789abcdef", "fedcba9876543210fedcba9876543210");
        let root = std::env::temp_dir().join(format!("rl-demo-counter-epic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let old = root.join(r"EpicGamesLauncher\Saved\Data");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join(format!("{a}.dat")), "").unwrap();
        fs::write(old.join("other.dat"), "").unwrap();
        fs::create_dir_all(root.join(EGL2).join(r"cache\prod\account").join(b)).unwrap();
        assert_eq!(accounts_in(&root), [a, b]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn finds_only_finished_installs() {
        let line = |id: &str, app: &str, complete: bool| {
            format!(
                r#"{{"installationId":"{id}","complete":{complete},"dir":"C:\\Games\\{app}","artifactId":"{app}"}}"#
            )
        };
        let started = [r#"{"version":1,"entries":0}"#.into(), line("1", APP, false), line("2", "Fortnite", true)];
        assert!(installs_in(&started.join("\n")).is_empty());
        let finished = [started.join("\n"), line("1", APP, true)];
        assert_eq!(installs_in(&finished.join("\n")), [PathBuf::from(r"C:\Games\Sugar")]);
    }
}
