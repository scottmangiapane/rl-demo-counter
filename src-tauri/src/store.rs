//! Everything worth keeping, in one JSON file. Written to a temp file and
//! renamed, with the previous version kept as a backup, so a crash or power
//! cut can't lose the count.

use crate::tracker::Ledger;
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Position {
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    MiddleRight,
    BottomLeft,
    /// `underBoost` was the default up to 0.2.0.
    #[default]
    #[serde(alias = "underBoost")]
    BottomCenter,
    BottomRight,
    /// Centred on top of the boost gauge, at the game's default HUD size.
    AboveBoost,
}

/// Whether and where the overlay shows: a position, then a nudge from there
/// for custom HUD sizes and other overlays.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Placement {
    pub show: bool,
    pub position: Position,
    /// Percent of the game's width, positive to the right.
    pub x: f64,
    /// Percent of the game's height, positive downward.
    pub y: f64,
}

impl Default for Placement {
    fn default() -> Self {
        Self { show: true, position: Position::default(), x: 0.0, y: 0.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub in_match: Placement,
    pub between: Placement,
    pub opacity: f64,
    pub scale: f64,
    pub start_at_login: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            in_match: Placement::default(),
            between: Placement::default(),
            opacity: 0.75,
            scale: 1.0,
            start_at_login: true,
        }
    }
}

impl Settings {
    /// The same limits as the controls in settings.html.
    pub fn clamped(mut self) -> Self {
        for placement in [&mut self.in_match, &mut self.between] {
            placement.x = placement.x.clamp(-100.0, 100.0);
            placement.y = placement.y.clamp(-100.0, 100.0);
        }
        self.opacity = self.opacity.clamp(0.2, 1.0);
        self.scale = self.scale.clamp(0.6, 2.5);
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Saved {
    pub setup_done: bool,
    #[serde(deserialize_with = "or_default")]
    pub settings: Settings,
    pub ledger: Ledger,
}

/// Settings this version can't read, say from a newer one, go back to their
/// defaults rather than taking the count down with them.
fn or_default<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Settings, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn open(dir: &Path) -> (Self, Saved) {
        let path = dir.join("demo-count.json");
        let read = |p: &Path| serde_json::from_slice::<Saved>(&fs::read(p).ok()?).ok();
        let saved = read(&path).or_else(|| {
            // If it exists but is unreadable, set it aside so the next save
            // can't copy it over the good backup.
            let _ = fs::rename(&path, path.with_extension("json.broken"));
            read(&path.with_extension("json.bak"))
        });
        (Self { path }, saved.unwrap_or_default())
    }

    pub fn save(&self, saved: &Saved) -> io::Result<()> {
        let temp = self.path.with_extension("json.tmp");
        let mut file = fs::File::create(&temp)?;
        file.write_all(&serde_json::to_vec(saved)?)?;
        file.sync_all()?;
        drop(file);
        if self.path.exists() {
            fs::copy(&self.path, self.path.with_extension("json.bak"))?;
        }
        fs::rename(&temp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Saved {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn round_trips_and_falls_back_to_the_backup() {
        let dir = std::env::temp_dir().join(format!("rl-demo-count-store-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (store, mut saved) = Store::open(&dir);
        assert!(!saved.setup_done);
        saved.setup_done = true;
        saved.ledger.base = 5;
        store.save(&saved).unwrap();
        saved.ledger.base = 6;
        store.save(&saved).unwrap();
        assert_eq!(Store::open(&dir).1, saved);
        fs::write(dir.join("demo-count.json"), "{ nope").unwrap();
        assert_eq!(Store::open(&dir).1.ledger.base, 5);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_settings_get_their_defaults() {
        let saved = parse(r#"{"setupDone":true,"settings":{"opacity":0.5,"between":{"position":"topLeft"}}}"#);
        assert_eq!(saved.settings.opacity, 0.5);
        assert_eq!(saved.settings.between, Placement { position: Position::TopLeft, ..Default::default() });
        assert_eq!(saved.settings.in_match, Placement::default());
    }

    #[test]
    fn unreadable_settings_never_cost_the_count() {
        let saved = parse(r#"{"setupDone":true,"ledger":{"base":7},"settings":{"inMatch":{"position":"moon"}}}"#);
        assert!(saved.setup_done);
        assert_eq!((saved.ledger.base, saved.settings), (7, Settings::default()));
    }

    #[test]
    fn the_old_default_position_becomes_the_new_one() {
        let saved = parse(r#"{"settings":{"scale":1.5,"inMatch":{"position":"underBoost","x":2}}}"#);
        assert_eq!(saved.settings.scale, 1.5);
        assert_eq!(saved.settings.in_match, Placement { x: 2.0, ..Default::default() });
    }
}
