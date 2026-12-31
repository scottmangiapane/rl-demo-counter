//! Everything worth keeping, in one JSON file. Written to a temp file and
//! renamed, with the previous version kept as a backup, so a crash or power
//! cut can't lose the count.

use crate::tracker::Ledger;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Position {
    /// Centred under the boost gauge, at the game's default HUD size.
    #[default]
    UnderBoost,
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    MiddleRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

/// Where the overlay goes: a position, then a nudge from there for custom HUD
/// sizes and other overlays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Spot {
    pub position: Position,
    /// Percent of the game's width, positive to the right.
    pub x: f64,
    /// Percent of the game's height, positive downward.
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub show_in_match: bool,
    pub show_between: bool,
    pub in_match: Spot,
    pub between: Spot,
    pub opacity: f64,
    pub scale: f64,
    pub start_at_login: bool,
    /// Up to 0.1.7: one position for both. Moved into the spots when loaded.
    #[serde(skip_serializing)]
    position: Option<Position>,
}

impl Settings {
    fn upgrade(&mut self) {
        if let Some(position) = self.position.take() {
            self.in_match.position = position;
            self.between.position = position;
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            show_in_match: true,
            show_between: true,
            in_match: Spot::default(),
            between: Spot::default(),
            opacity: 0.75,
            scale: 1.0,
            start_at_login: true,
            position: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Saved {
    /// False until the player has entered their starting count.
    pub setup_done: bool,
    pub settings: Settings,
    pub ledger: Ledger,
}

pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn open(dir: &Path) -> (Self, Saved) {
        let path = dir.join("demo-count.json");
        let read = |p: &Path| serde_json::from_slice::<Saved>(&fs::read(p).ok()?).ok();
        let mut saved = read(&path);
        if saved.is_none() {
            // If it exists but is unreadable, set it aside so the next save
            // can't copy it over the good backup.
            let _ = fs::rename(&path, path.with_extension("json.broken"));
            saved = read(&path.with_extension("json.bak"));
        }
        let mut saved = saved.unwrap_or_default();
        saved.settings.upgrade();
        (Self { path }, saved)
    }

    pub fn save(&self, saved: &Saved) -> io::Result<()> {
        fs::create_dir_all(self.path.parent().expect("file has a parent"))?;
        let temp = self.path.with_extension("json.tmp");
        let mut f = fs::File::create(&temp)?;
        f.write_all(&serde_json::to_vec(saved)?)?;
        f.sync_all()?;
        drop(f);
        if self.path.exists() {
            fs::copy(&self.path, self.path.with_extension("json.bak"))?;
        }
        fs::rename(&temp, &self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_falls_back_to_the_backup() {
        let dir = std::env::temp_dir().join(format!("rl-demo-count-store-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (store, mut saved) = Store::open(&dir);
        assert!(!saved.setup_done);
        saved.setup_done = true;
        saved.ledger.base = 5;
        store.save(&saved).unwrap();
        saved.ledger.base = 6;
        store.save(&saved).unwrap();
        assert_eq!(Store::open(&dir).1.ledger.base, 6);
        fs::write(dir.join("demo-count.json"), "{ nope").unwrap();
        assert_eq!(Store::open(&dir).1.ledger.base, 5);
    }

    #[test]
    fn older_files_gain_new_settings() {
        let s: Saved = serde_json::from_str(r#"{"setupDone":true,"settings":{"opacity":0.5}}"#).unwrap();
        assert_eq!(s.settings.opacity, 0.5);
        assert!(s.settings.show_in_match);
        // 0.1.0 stored a dragged position; it must not make the file unreadable.
        let s: Saved = serde_json::from_str(
            r#"{"setupDone":true,"ledger":{"base":7},"settings":{"spot":{"from_right":true,"x":0.1,"from_bottom":true,"y":0.1},"betweenSpot":null}}"#,
        )
        .unwrap();
        assert_eq!((s.ledger.base, s.settings.in_match.position), (7, Position::UnderBoost));
    }
    #[test]
    fn one_position_becomes_two() {
        let mut s: Settings = serde_json::from_str(r#"{"position":"bottomLeft","includePrivate":true}"#).unwrap();
        s.upgrade();
        assert_eq!((s.in_match.position, s.between.position), (Position::BottomLeft, Position::BottomLeft));
        assert!(!serde_json::to_string(&s).unwrap().contains(r#""position":null"#));
    }
}
