//! Keeps Rocket League's Stats API switched on.
//!
//! The setting is `PacketSendRate` in `TAStatsAPI.ini`, or
//! `DefaultStatsAPI.ini` when that doesn't exist. Sources disagree on whether
//! the first lives in Documents or in the install folder, so every copy found
//! is kept enabled. Game updates can put the default back, which is why this
//! is re-checked whenever the game isn't running rather than once at setup.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

const SECTION: &str = "TAGame.MatchStatsExporter_TA";
const NAMES: [&str; 2] = ["TAStatsAPI.ini", "DefaultStatsAPI.ini"];
/// Updates per second. Only a running count is read, so slow is plenty.
const RATE: &str = "10";
pub const DEFAULT_PORT: u16 = 49123;

#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub found: bool,
    /// A file had to be changed. If the game is open it needs a restart.
    pub changed: bool,
    pub error: Option<String>,
    pub port: u16,
}

pub fn ensure_enabled() -> Outcome {
    ensure_enabled_in(&config_dirs())
}

/// `dirs` in the order the game prefers them.
fn ensure_enabled_in(dirs: &[PathBuf]) -> Outcome {
    let files: Vec<PathBuf> = dirs
        .iter()
        .flat_map(|d| NAMES.iter().map(|n| d.join(n)))
        .filter(|p| p.is_file())
        .collect();

    let mut out = Outcome { found: !files.is_empty(), changed: false, error: None, port: DEFAULT_PORT };
    let mut port = None;
    for file in &files {
        match enable(file) {
            Ok((changed, p)) => {
                out.changed |= changed;
                port = port.or(p);
            }
            Err(e) => out.error = Some(format!("{}: {e}", file.display())),
        }
    }
    // No config anywhere, but the game's folder is there: create ours.
    if files.is_empty() {
        if let Some(dir) = dirs.iter().find(|d| d.is_dir()) {
            let file = dir.join(NAMES[0]);
            match fs::write(&file, format!("[{SECTION}]\r\nPacketSendRate={RATE}\r\nPort={DEFAULT_PORT}\r\n")) {
                Ok(()) => (out.found, out.changed) = (true, true),
                Err(e) => out.error = Some(format!("{}: {e}", file.display())),
            }
        }
    }
    out.port = port.unwrap_or(DEFAULT_PORT);
    out
}

fn enable(path: &Path) -> io::Result<(bool, Option<u16>)> {
    let bytes = fs::read(path)?;
    // Unreal writes UTF-16 when it feels like it. Keep whatever is there.
    let utf16 = bytes.starts_with(&[0xff, 0xfe]);
    let text = if utf16 {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
    };

    let port = read_key(&text, "Port").and_then(|v| v.parse().ok()).filter(|&p| p != 0);
    let rate = read_key(&text, "PacketSendRate").and_then(|v| v.parse::<f32>().ok());
    // Another tool may want a faster rate; anything valid is left alone.
    if rate.is_some_and(|r| r > 0.0 && r <= 120.0) {
        return Ok((false, port));
    }

    let text = set_key(&text, "PacketSendRate", RATE);
    let bytes = if utf16 {
        [0xff, 0xfe].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect()
    } else {
        text.into_bytes()
    };
    let backup = path.with_extension("ini.bak");
    if !backup.exists() {
        fs::copy(path, backup)?;
    }
    fs::write(path, bytes)?;
    Ok((true, port))
}

fn section_header(line: &str) -> Option<&str> {
    line.trim().trim_start_matches('\u{feff}').strip_prefix('[')?.strip_suffix(']')
}

fn key_value(line: &str) -> Option<(&str, &str)> {
    let (k, v) = line.split_once('=')?;
    Some((k.trim(), v.split(';').next().unwrap_or("").trim()))
}

fn read_key<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    for line in text.lines() {
        if let Some(name) = section_header(line) {
            inside = name.eq_ignore_ascii_case(SECTION);
        } else if inside {
            match key_value(line) {
                Some((k, v)) if k.eq_ignore_ascii_case(key) => return Some(v),
                _ => {}
            }
        }
    }
    None
}

fn set_key(text: &str, key: &str, value: &str) -> String {
    let eol = if text.contains("\r\n") || text.is_empty() { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let wanted = format!("{key}={value}");
    let header = lines
        .iter()
        .position(|l| section_header(l).is_some_and(|n| n.eq_ignore_ascii_case(SECTION)));
    match header {
        None => lines.extend([format!("[{SECTION}]"), wanted]),
        Some(h) => {
            let end = lines[h + 1..]
                .iter()
                .position(|l| section_header(l).is_some())
                .map_or(lines.len(), |i| h + 1 + i);
            let existing = (h + 1..end)
                .find(|&i| key_value(&lines[i]).is_some_and(|(k, _)| k.eq_ignore_ascii_case(key)));
            match existing {
                Some(i) => lines[i] = wanted,
                None => lines.insert(h + 1, wanted),
            }
        }
    }
    lines.join(eol) + eol
}

#[cfg(not(windows))]
fn config_dirs() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(windows)]
fn config_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(docs) = dirs::document_dir() {
        out.push(docs.join("My Games").join("Rocket League"));
    }
    out.extend(epic_installs());
    if let Some(steam) = steam_root() {
        out.extend(steam_libraries(&steam).map(|l| l.join("steamapps").join("common").join("rocketleague")));
    }
    let mut out: Vec<PathBuf> = out.into_iter().map(|d| d.join("TAGame").join("Config")).collect();
    out.dedup();
    out
}

#[cfg(windows)]
pub fn steam_root() -> Option<PathBuf> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let registry = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Valve\\Steam")
        .and_then(|k| k.get_value::<String, _>("SteamPath"))
        .ok()
        .map(PathBuf::from);
    let default = std::env::var_os("ProgramFiles(x86)").map(|p| PathBuf::from(p).join("Steam"));
    [registry, default].into_iter().flatten().find(|p| p.is_dir())
}

#[cfg(windows)]
fn steam_libraries(root: &Path) -> impl Iterator<Item = PathBuf> {
    let vdf = fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default();
    let extra: Vec<PathBuf> = vdf
        .lines()
        .filter_map(|l| l.trim().strip_prefix("\"path\""))
        .map(|v| PathBuf::from(v.trim().trim_matches('"').replace("\\\\", "\\")))
        .collect();
    std::iter::once(root.to_owned()).chain(extra)
}

/// Folder under `%LOCALAPPDATA%` of the 2026 Epic launcher.
pub const EPIC_LAUNCHER_2: &str = "com.epicgames.eglv2";

/// "Sugar" is Rocket League's Epic app name.
const EPIC_APP: &str = "Sugar";

#[cfg(windows)]
fn epic_installs() -> Vec<PathBuf> {
    let data = std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into());
    let manifests = PathBuf::from(data).join(r"Epic\EpicGamesLauncher\Data\Manifests");
    let old = fs::read_dir(manifests)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "item"))
        .filter_map(|f| serde_json::from_str::<serde_json::Value>(&fs::read_to_string(f.path()).ok()?).ok())
        .filter(|m| m["AppName"] == EPIC_APP || m["DisplayName"] == "Rocket League")
        .filter_map(|m| m["InstallLocation"].as_str().map(PathBuf::from));
    let new = std::env::var_os("LOCALAPPDATA")
        .and_then(|p| fs::read_to_string(PathBuf::from(p).join(EPIC_LAUNCHER_2).join("installations.jsonl")).ok())
        .map(|log| epic_installs_in(&log))
        .unwrap_or_default();
    old.chain(new).collect()
}

/// Reads the new launcher's `installations.jsonl`, one install per line. If an
/// install is listed twice the last line wins. Unfinished downloads are
/// skipped: changing a file the launcher is still writing could break them.
#[cfg_attr(not(windows), allow(dead_code))]
fn epic_installs_in(log: &str) -> Vec<PathBuf> {
    let mut latest = std::collections::BTreeMap::new();
    for m in log.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()) {
        if m["artifactId"] == EPIC_APP {
            if let Some(dir) = m["dir"].as_str() {
                latest.insert(m["installationId"].as_str().unwrap_or(dir).to_owned(), (m["complete"] == true, dir.to_owned()));
            }
        }
    }
    latest.into_values().filter(|(complete, _)| *complete).map(|(_, dir)| dir.into()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rl-demo-count-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn finds_finished_installs_from_the_new_epic_launcher() {
        let line = |complete: bool| {
            format!(r#"{{"installationId":"1","complete":{complete},"dir":"C:\\Games\\rocketleague","artifactId":"Sugar"}}"#)
        };
        let head = r#"{"version":1,"entries":0}"#;
        let other = r#"{"installationId":"2","complete":true,"dir":"C:\\Games\\other","artifactId":"Fortnite"}"#;
        assert!(epic_installs_in(&format!("{head}\n{}\n{other}\n", line(false))).is_empty());
        let log = format!("{head}\n{}\n{other}\n{}\n", line(false), line(true));
        assert_eq!(epic_installs_in(&log), [PathBuf::from(r"C:\Games\rocketleague")]);
    }

    #[test]
    fn enables_once_and_keeps_everything_else() {
        let dir = temp("enable");
        let file = dir.join("DefaultStatsAPI.ini");
        let before = "[Other]\r\nPort=1\r\n[TAGame.MatchStatsExporter_TA]\r\n; hi\r\nPort=5000\r\nPacketSendRate=0\r\nWebPort=49124\r\n";
        fs::write(&file, before).unwrap();
        let out = ensure_enabled_in(&[dir.clone()]);
        assert!(out.changed && out.error.is_none());
        assert_eq!(out.port, 5000);
        assert_eq!(fs::read_to_string(&file).unwrap(), before.replace("Rate=0", "Rate=10"));
        assert_eq!(fs::read_to_string(dir.join("DefaultStatsAPI.ini.bak")).unwrap(), before);
        assert!(!ensure_enabled_in(&[dir]).changed);
    }

    #[test]
    fn re_enables_after_an_update_resets_the_file() {
        let dir = temp("update");
        let file = dir.join("TAStatsAPI.ini");
        fs::write(&file, "[TAGame.MatchStatsExporter_TA]\nPacketSendRate=60\n").unwrap();
        assert!(!ensure_enabled_in(&[dir.clone()]).changed);
        fs::write(&file, "[TAGame.MatchStatsExporter_TA]\nPacketSendRate=0.0\n").unwrap();
        assert!(ensure_enabled_in(&[dir]).changed);
    }

    #[test]
    fn handles_utf16_and_missing_section() {
        let dir = temp("utf16");
        let file = dir.join("TAStatsAPI.ini");
        let bytes: Vec<u8> = [0xff, 0xfe].into_iter().chain("[X]\r\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        fs::write(&file, bytes).unwrap();
        assert!(ensure_enabled_in(&[dir.clone()]).changed);
        assert!(!ensure_enabled_in(&[dir]).changed);
        assert!(fs::read(&file).unwrap().starts_with(&[0xff, 0xfe]));
    }

    #[test]
    fn creates_a_file_only_where_the_game_lives() {
        let dir = temp("create");
        assert!(!ensure_enabled_in(&[dir.join("nope")]).found);
        assert!(ensure_enabled_in(&[dir.clone()]).changed);
        assert!(dir.join("TAStatsAPI.ini").is_file());
    }
}
