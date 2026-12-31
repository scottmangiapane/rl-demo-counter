//! The counting rules. Pure state machine: Stats API messages in, demo total
//! out. No I/O, so every rule here is unit tested.
//!
//! The model is a ledger: a base number plus one entry per match, holding that
//! match's final demo count. Typing in a total moves the base and nothing else,
//! so what a match says about itself never changes behind the player's back. The
//! API reports demos as a running per-match count, so an entry is always
//! *set*, never incremented, which makes reconnects and restarts harmless.
//!
//! Rocket League only adds a match to career stats when it finishes, so a
//! match stays provisional until the API says there is a winner.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Playlists that never reach career stats: offline season, offline
/// splitscreen, training, workshop, training editor, custom training.
const OFFLINE_PLAYLISTS: [i64; 6] = [7, 8, 9, 19, 20, 21];
const PRIVATE_PLAYLIST: i64 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Online,
    Private,
    Offline,
    /// Online match, but the game did not say which playlist.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Still being played, or left and not (yet) rejoined.
    Unfinished,
    Finished,
    NoContest,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: u64,
    pub guid: String,
    pub started_at: u64,
    pub kind: Kind,
    pub playlist: Option<i64>,
    pub demos: u32,
    pub status: Status,
    /// The player's manual decision, which beats the rules.
    #[serde(default)]
    pub counted_override: Option<bool>,
    /// Up to 0.1.7: already part of `base`. Undone when loaded.
    #[serde(default, skip_serializing)]
    settled: bool,
}

impl Entry {
    pub fn counted(&self) -> bool {
        self.counted_override.unwrap_or(self.status == Status::Finished && self.kind == Kind::Online)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Ledger {
    /// What the total would be with no match counted. Can go negative, if the
    /// player corrects the total to less than the matches add up to.
    pub base: i64,
    pub entries: Vec<Entry>,
    pub next_id: u64,
    /// The account being counted, e.g. `Steam|7656…|0`.
    pub player_id: Option<String>,
    /// The same player on other platforms. Linked Steam and Epic accounts
    /// share one career, but matches carry the id of whichever was launched.
    pub linked_ids: Vec<String>,
    pub player_name: Option<String>,
}

impl Ledger {
    fn from_matches(&self) -> i64 {
        self.entries.iter().filter(|e| e.counted()).map(|e| i64::from(e.demos)).sum()
    }

    pub fn total(&self) -> u64 {
        (self.base + self.from_matches()).max(0) as u64
    }

    fn unsettle(&mut self) {
        for e in self.entries.iter_mut().filter(|e| e.settled) {
            e.settled = false;
            if e.counted() {
                self.base -= i64::from(e.demos);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    None,
    Playing,
    /// Winner declared. Demos may still tick up once from the final frame.
    Ended,
}

pub struct Tracker {
    pub ledger: Ledger,
    phase: Phase,
    /// Ledger id of the match on screen.
    current: Option<u64>,
    /// A history replay is open; everything it emits is old news.
    replay: bool,
    /// The game announced a fresh match since the last one ended. Needed
    /// because a private lobby can rematch without a new GUID.
    announced: bool,
    /// Players in the latest match when none could be identified as us. Kept
    /// after it ends: nobody reads settings in the middle of a match.
    pub unidentified: Vec<PlayerRef>,
    last_tick: u64,
    /// The ledger has changes that aren't saved yet.
    pub changed: bool,
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

pub fn classify(guid: &str, playlist: Option<i64>) -> Kind {
    match playlist {
        // The API only sets a GUID for online and LAN matches.
        _ if guid.is_empty() => Kind::Offline,
        Some(p) if OFFLINE_PLAYLISTS.contains(&p) => Kind::Offline,
        Some(PRIVATE_PLAYLIST) => Kind::Private,
        // Anything else is matchmaking. New limited-time modes get new ids,
        // so unknown numbers must count rather than be skipped.
        Some(p) if p >= 0 => Kind::Online,
        _ => Kind::Unknown,
    }
}

impl Tracker {
    pub fn new(mut ledger: Ledger) -> Self {
        ledger.unsettle();
        Self {
            ledger,
            phase: Phase::None,
            current: None,
            replay: false,
            announced: false,
            unidentified: Vec::new(),
            last_tick: 0,
            changed: false,
        }
    }

    pub fn in_match(&self) -> bool {
        self.phase == Phase::Playing
    }

    fn entry(&self, id: u64) -> Option<&Entry> {
        self.ledger.entries.iter().rev().find(|e| e.id == id)
    }

    fn entry_mut(&mut self, id: u64) -> Option<&mut Entry> {
        self.ledger.entries.iter_mut().rev().find(|e| e.id == id)
    }

    pub fn current_entry(&self) -> Option<&Entry> {
        self.current.and_then(|id| self.entry(id))
    }

    /// Demos in the match being played that will count if it is finished.
    pub fn pending(&self) -> u32 {
        if self.phase != Phase::Playing {
            return 0;
        }
        self.current_entry()
            .filter(|e| e.status == Status::Unfinished && e.counted_override.is_none() && e.kind == Kind::Online)
            .map_or(0, |e| e.demos)
    }

    /// The player typed in their career total. Every match keeps its own
    /// setting; only the base moves to make the sum come out right.
    pub fn set_total(&mut self, total: u64) {
        self.ledger.base = total as i64 - self.ledger.from_matches();
        self.changed = true;
    }

    pub fn set_counted(&mut self, id: u64, counted: bool) {
        if let Some(e) = self.entry_mut(id) {
            e.counted_override = Some(counted);
            self.changed = true;
        }
    }

    pub fn set_player(&mut self, player: Option<PlayerRef>) {
        self.changed = true;
        self.unidentified.clear();
        self.ledger.linked_ids.clear();
        match player {
            Some(p) => {
                self.ledger.player_id = Some(p.id);
                self.ledger.player_name = Some(p.name);
            }
            None => {
                self.ledger.player_id = None;
                self.ledger.player_name = None;
            }
        }
    }

    /// The game closed, or went quiet. The match may still be rejoined, so
    /// its entry stays open.
    pub fn disconnected(&mut self) {
        self.leave();
        self.replay = false;
    }

    /// The API is silent in menus. If `MatchDestroyed` was missed, notice.
    pub fn expire(&mut self, now: u64) {
        if self.phase != Phase::None && now.saturating_sub(self.last_tick) > 10 {
            self.leave();
        }
    }

    fn leave(&mut self) {
        self.phase = Phase::None;
        self.current = None;
        self.announced = false;
    }

    /// `accounts` are `Platform|Uid|` prefixes for accounts signed in on this
    /// PC, used to learn which player is us.
    pub fn handle(&mut self, event: &str, data: &Value, now: u64, accounts: &[String]) {
        match event {
            "UpdateState" => self.tick(data, now, accounts),
            "ReplayCreated" => {
                self.leave();
                self.replay = true;
            }
            "MatchDestroyed" => {
                self.leave();
                self.replay = false;
            }
            _ if self.replay => {}
            "MatchCreated" | "MatchInitialized" => self.announced = true,
            "MatchEnded" => {
                let winner = data.get("WinnerTeamNum").and_then(Value::as_i64);
                let status = if winner.is_some_and(|w| w < 0) {
                    Status::NoContest
                } else {
                    Status::Finished
                };
                self.finish(text(data, "MatchGuid"), status);
            }
            // Final frame is in; freeze the count.
            "PodiumStart" if self.phase == Phase::Ended => self.current = None,
            _ => {}
        }
    }

    fn finish(&mut self, guid: &str, status: Status) {
        if self.phase != Phase::Playing {
            return;
        }
        self.phase = Phase::Ended;
        self.announced = false;
        if let Some(e) = self.current.and_then(|id| self.entry_mut(id)) {
            if guid.is_empty() || e.guid == guid {
                e.status = status;
                self.changed = true;
            }
        }
    }

    fn tick(&mut self, data: &Value, now: u64, accounts: &[String]) {
        self.last_tick = now;
        if self.replay {
            return;
        }
        let game = data.get("Game").unwrap_or(&Value::Null);
        let guid = text(data, "MatchGuid");
        let has_winner = flag(game, "bHasWinner");
        let playlist = game.get("PlaylistId").and_then(Value::as_i64);
        let kind = classify(guid, playlist);

        // A new GUID, or a rematch on the old one.
        let changed = self.current_entry().is_some_and(|e| e.guid != guid);
        if changed || (self.phase == Phase::Ended && self.announced && !has_winner) {
            self.current = None;
            self.phase = Phase::None;
        }
        if self.phase == Phase::Ended && self.current.is_none() {
            return;
        }
        if self.phase == Phase::None {
            if has_winner {
                // Joined at the podium. If this is a match we were following
                // when the app restarted, the result is still good.
                self.resume_finished(guid, data);
                return;
            }
            self.phase = Phase::Playing;
        }

        // Goal replays re-run old events; their numbers can't be trusted.
        if !flag(game, "bReplay") && kind != Kind::Offline {
            if let Some(demos) = self.find_me(data, accounts) {
                self.record(guid, kind, playlist, demos, now);
            }
        }
        if has_winner && self.phase == Phase::Playing {
            self.finish(guid, Status::Finished);
        }
    }

    fn resume_finished(&mut self, guid: &str, data: &Value) {
        let demos = self.find_me(data, &[]);
        if let Some(e) = self
            .ledger
            .entries
            .iter_mut()
            .rev()
            .find(|e| !guid.is_empty() && e.guid == guid)
        {
            if e.status == Status::Unfinished {
                e.status = Status::Finished;
                e.demos = e.demos.max(demos.unwrap_or(0));
                self.changed = true;
            }
        }
        self.phase = Phase::Ended;
        self.current = None;
        self.announced = false;
    }

    fn record(&mut self, guid: &str, kind: Kind, playlist: Option<i64>, demos: u32, now: u64) {
        if self.current.is_none() {
            let known = self.ledger.entries.iter().rev().find(|e| e.guid == guid);
            self.current = match known {
                // Rejoined, or the app restarted mid-match.
                Some(e) if e.status == Status::Unfinished => Some(e.id),
                // Already finished: only a newly announced match is a rematch.
                Some(_) if !self.announced => return,
                _ => {
                    let id = self.ledger.next_id;
                    self.ledger.next_id += 1;
                    self.changed = true;
                    self.ledger.entries.push(Entry {
                        id,
                        guid: guid.to_owned(),
                        started_at: now,
                        kind,
                        playlist,
                        demos: 0,
                        status: Status::Unfinished,
                        counted_override: None,
                        settled: false,
                    });
                    Some(id)
                }
            };
            self.announced = false;
        }
        if let Some(e) = self.current.and_then(|id| self.entry_mut(id)) {
            let before = (e.demos, e.kind, e.playlist);
            e.demos = e.demos.max(demos);
            if kind != Kind::Unknown {
                e.kind = kind;
                e.playlist = playlist;
            }
            self.changed |= before != (e.demos, e.kind, e.playlist);
        }
    }

    fn find_me(&mut self, data: &Value, accounts: &[String]) -> Option<u32> {
        let players = data.get("Players")?.as_array()?;
        let demos = |p: &Value| p.get("Demos").and_then(Value::as_u64).unwrap_or(0) as u32;

        let known: Vec<&String> = self.ledger.player_id.iter().chain(&self.ledger.linked_ids).collect();
        if let Some(me) = known.iter().find_map(|id| players.iter().find(|p| text(p, "PrimaryId") == **id)) {
            let name = text(me, "Name");
            if !name.is_empty() && self.ledger.player_name.as_deref() != Some(name) {
                self.ledger.player_name = Some(name.to_owned());
                self.changed = true;
            }
            return Some(demos(me));
        }

        // One account per platform: that is all that can be linked, so a
        // second Steam account, say, is someone else's career.
        let platform = |id: &str| id.split('|').next().unwrap_or_default().to_owned();
        let taken: Vec<String> = known.iter().map(|id| platform(id)).collect();
        let mut mine = players.iter().filter(|p| {
            let id = text(p, "PrimaryId");
            accounts.iter().any(|a| id.starts_with(a.as_str())) && !taken.contains(&platform(id))
        });
        if let (Some(me), None) = (mine.next(), mine.next()) {
            let (id, name) = (text(me, "PrimaryId").to_owned(), text(me, "Name").to_owned());
            if self.ledger.player_id.is_none() {
                self.set_player(Some(PlayerRef { id, name }));
            } else {
                self.ledger.linked_ids.push(id);
                self.ledger.player_name = Some(name);
                self.changed = true;
            }
            return Some(demos(me));
        }
        if self.ledger.player_id.is_some() {
            return None;
        }

        self.unidentified = players
            .iter()
            .map(|p| PlayerRef { id: text(p, "PrimaryId").to_owned(), name: text(p, "Name").to_owned() })
            .filter(|p| !p.id.is_empty() && !p.id.starts_with("Unknown|"))
            .collect();
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ME: &str = "Steam|1|0";

    fn tracker(base: u64) -> Tracker {
        let mut t = Tracker::new(Ledger { player_id: Some(ME.into()), ..Default::default() });
        t.set_total(base);
        t
    }

    fn state(guid: &str, playlist: i64, demos: u32) -> Value {
        json!({
            "MatchGuid": guid,
            "Players": [
                { "Name": "Them", "PrimaryId": "Epic|2|0", "Demos": 9 },
                { "Name": "Me", "PrimaryId": ME, "Demos": demos },
            ],
            "Game": { "PlaylistId": playlist, "bHasWinner": false, "bReplay": false },
        })
    }

    fn won(mut s: Value) -> Value {
        s["Game"]["bHasWinner"] = json!(true);
        s
    }

    fn send(t: &mut Tracker, event: &str, data: Value) {
        t.handle(event, &data, 100, &[]);
    }

    fn play(t: &mut Tracker, guid: &str, playlist: i64, demos: u32) {
        send(t, "MatchCreated", json!({ "MatchGuid": guid }));
        send(t, "MatchInitialized", json!({ "MatchGuid": guid }));
        for d in 0..=demos {
            send(t, "UpdateState", state(guid, playlist, d));
        }
    }

    fn end(t: &mut Tracker, guid: &str) {
        send(t, "MatchEnded", json!({ "MatchGuid": guid, "WinnerTeamNum": 1 }));
        send(t, "PodiumStart", json!({ "MatchGuid": guid }));
        send(t, "MatchDestroyed", json!({ "MatchGuid": guid }));
    }

    #[test]
    fn finished_online_match_counts() {
        let mut t = tracker(1000);
        play(&mut t, "a", 11, 3);
        assert_eq!((t.ledger.total(), t.pending()), (1000, 3));
        end(&mut t, "a");
        assert_eq!((t.ledger.total(), t.pending()), (1003, 0));
    }

    #[test]
    fn several_matches_add_up() {
        let mut t = tracker(10);
        for (guid, playlist, demos) in [("a", 1, 2), ("b", 13, 0), ("c", 34, 5)] {
            play(&mut t, guid, playlist, demos);
            end(&mut t, guid);
        }
        assert_eq!(t.ledger.total(), 17);
    }

    #[test]
    fn new_limited_time_playlists_count() {
        let mut t = tracker(0);
        play(&mut t, "a", 999, 2);
        end(&mut t, "a");
        assert_eq!(t.ledger.total(), 2);
    }

    #[test]
    fn leaving_early_does_not_count() {
        let mut t = tracker(1000);
        play(&mut t, "a", 11, 3);
        send(&mut t, "MatchDestroyed", json!({ "MatchGuid": "a" }));
        assert_eq!((t.ledger.total(), t.pending()), (1000, 0));
        play(&mut t, "b", 11, 1);
        end(&mut t, "b");
        assert_eq!(t.ledger.total(), 1001);
    }

    #[test]
    fn leaving_then_rejoining_and_finishing_counts_once() {
        let mut t = tracker(1000);
        play(&mut t, "a", 11, 3);
        send(&mut t, "MatchDestroyed", json!({ "MatchGuid": "a" }));
        play(&mut t, "a", 11, 4);
        end(&mut t, "a");
        assert_eq!(t.ledger.total(), 1004);
        assert_eq!(t.ledger.entries.len(), 1);
    }

    #[test]
    fn private_matches_are_listed_but_not_counted() {
        let mut t = tracker(1000);
        play(&mut t, "a", 6, 4);
        assert_eq!(t.pending(), 0);
        end(&mut t, "a");
        assert_eq!((t.ledger.total(), t.ledger.entries.len()), (1000, 1));
    }

    #[test]
    fn offline_and_training_never_count() {
        let mut t = tracker(1000);
        for (guid, playlist) in [("", 0), ("", 11), ("x", 8), ("y", 9), ("z", 21)] {
            play(&mut t, guid, playlist, 5);
            end(&mut t, guid);
        }
        assert_eq!(t.ledger.total(), 1000);
        assert!(t.ledger.entries.is_empty());
    }

    #[test]
    fn history_replays_never_count() {
        let mut t = tracker(1000);
        send(&mut t, "ReplayCreated", json!({ "MatchGuid": "old" }));
        play(&mut t, "old", 11, 6);
        send(&mut t, "MatchEnded", json!({ "MatchGuid": "old", "WinnerTeamNum": 0 }));
        send(&mut t, "MatchDestroyed", json!({ "MatchGuid": "old" }));
        assert_eq!(t.ledger.total(), 1000);
        play(&mut t, "new", 11, 1);
        end(&mut t, "new");
        assert_eq!(t.ledger.total(), 1001);
    }

    #[test]
    fn replay_announced_after_match_created_is_still_ignored() {
        let mut t = tracker(1000);
        send(&mut t, "MatchCreated", json!({ "MatchGuid": "old" }));
        send(&mut t, "ReplayCreated", json!({ "MatchGuid": "old" }));
        send(&mut t, "UpdateState", won(state("old", 11, 6)));
        assert_eq!(t.ledger.total(), 1000);
    }

    #[test]
    fn goal_replay_ticks_are_ignored() {
        let mut t = tracker(0);
        play(&mut t, "a", 11, 1);
        let mut s = state("a", 11, 8);
        s["Game"]["bReplay"] = json!(true);
        send(&mut t, "UpdateState", s);
        assert_eq!(t.pending(), 1);
    }

    #[test]
    fn no_contest_does_not_count() {
        let mut t = tracker(1000);
        play(&mut t, "a", 11, 3);
        send(&mut t, "MatchEnded", json!({ "MatchGuid": "a", "WinnerTeamNum": -1 }));
        assert_eq!(t.ledger.total(), 1000);
    }

    #[test]
    fn demo_on_the_final_frame_is_caught() {
        let mut t = tracker(0);
        play(&mut t, "a", 11, 2);
        send(&mut t, "MatchEnded", json!({ "MatchGuid": "a", "WinnerTeamNum": 0 }));
        send(&mut t, "UpdateState", won(state("a", 11, 3)));
        send(&mut t, "PodiumStart", json!({ "MatchGuid": "a" }));
        send(&mut t, "UpdateState", won(state("a", 11, 9)));
        assert_eq!(t.ledger.total(), 3);
    }

    #[test]
    fn missed_match_ended_is_recovered_from_the_winner_flag() {
        let mut t = tracker(0);
        play(&mut t, "a", 11, 2);
        send(&mut t, "UpdateState", won(state("a", 11, 2)));
        end(&mut t, "a");
        assert_eq!(t.ledger.total(), 2);
    }

    #[test]
    fn restart_mid_match_does_not_double_count() {
        let mut t = tracker(1000);
        play(&mut t, "a", 11, 3);
        let mut t = Tracker::new(t.ledger);
        send(&mut t, "UpdateState", state("a", 11, 4));
        assert_eq!(t.pending(), 4);
        end(&mut t, "a");
        assert_eq!(t.ledger.total(), 1004);
    }

    #[test]
    fn restart_during_the_scoreboard_keeps_the_result() {
        let mut t = tracker(1000);
        play(&mut t, "a", 11, 3);
        let mut t = Tracker::new(t.ledger);
        send(&mut t, "UpdateState", won(state("a", 11, 4)));
        send(&mut t, "UpdateState", won(state("a", 11, 4)));
        assert_eq!(t.ledger.total(), 1004);
    }

    #[test]
    fn restart_after_the_match_does_not_recount_it() {
        let mut t = tracker(1000);
        play(&mut t, "a", 11, 3);
        send(&mut t, "MatchEnded", json!({ "MatchGuid": "a", "WinnerTeamNum": 0 }));
        let mut t = Tracker::new(t.ledger);
        send(&mut t, "UpdateState", won(state("a", 11, 3)));
        send(&mut t, "UpdateState", state("a", 11, 3));
        end(&mut t, "a");
        assert_eq!(t.ledger.total(), 1003);
    }

    #[test]
    fn private_rematch_on_the_same_guid_is_a_new_match() {
        let mut t = tracker(0);
        play(&mut t, "a", 6, 3);
        send(&mut t, "MatchEnded", json!({ "MatchGuid": "a", "WinnerTeamNum": 0 }));
        send(&mut t, "PodiumStart", json!({ "MatchGuid": "a" }));
        play(&mut t, "a", 6, 2);
        end(&mut t, "a");
        assert_eq!(t.ledger.entries.iter().map(|e| e.demos).collect::<Vec<_>>(), [3, 2]);
    }

    #[test]
    fn typing_a_total_leaves_every_match_as_it_was() {
        let mut t = tracker(1000);
        play(&mut t, "a", 11, 3);
        end(&mut t, "a");
        play(&mut t, "b", 11, 2);
        t.set_total(2000);
        assert_eq!((t.ledger.total(), t.pending()), (2000, 2));
        assert!(t.ledger.entries[0].counted());
        end(&mut t, "b");
        assert_eq!(t.ledger.total(), 2002);
        // Switching a match off takes off what it added, before or after.
        t.set_counted(t.ledger.entries[0].id, false);
        assert_eq!(t.ledger.total(), 1999);
        t.set_counted(t.ledger.entries[0].id, true);
        assert_eq!(t.ledger.total(), 2002);
    }

    #[test]
    fn a_total_below_what_the_matches_add_up_to_works() {
        let mut t = tracker(0);
        play(&mut t, "a", 11, 5);
        end(&mut t, "a");
        t.set_total(2);
        assert_eq!(t.ledger.total(), 2);
        t.set_counted(0, false);
        assert_eq!(t.ledger.total(), 0);
    }

    #[test]
    fn totals_survive_the_move_from_settled_matches() {
        let entry = |id: u64, demos: u32, settled: bool, status: &str| {
            json!({ "id": id, "guid": id.to_string(), "startedAt": 0, "kind": "online", "playlist": 10,
                    "demos": demos, "status": status, "countedOverride": null, "settled": settled })
        };
        let ledger: Ledger = serde_json::from_value(json!({
            "base": 1000, "foldedPrivate": 9,
            "entries": [entry(0, 5, true, "finished"), entry(1, 7, true, "unfinished"), entry(2, 8, false, "finished")],
        }))
        .unwrap();
        let mut t = Tracker::new(ledger);
        assert_eq!(t.ledger.total(), 1008);
        let again: Ledger = serde_json::from_value(serde_json::to_value(&t.ledger).unwrap()).unwrap();
        assert_eq!(Tracker::new(again).ledger.total(), 1008);
        t.set_counted(0, false);
        assert_eq!(t.ledger.total(), 1003);
    }

    #[test]
    fn manual_override_wins_both_ways() {
        let mut t = tracker(100);
        play(&mut t, "a", 11, 3);
        send(&mut t, "MatchDestroyed", json!({}));
        let left = t.ledger.entries[0].id;
        t.set_counted(left, true);
        assert_eq!(t.ledger.total(), 103);
        t.set_counted(left, false);
        assert_eq!(t.ledger.total(), 100);
    }

    #[test]
    fn learns_the_account_from_this_pc_then_sticks_to_it() {
        let mut t = Tracker::new(Ledger::default());
        let accounts = ["Steam|1|".to_owned()];
        t.handle("UpdateState", &state("a", 11, 1), 1, &accounts);
        assert_eq!(t.ledger.player_id.as_deref(), Some(ME));
        assert_eq!(t.pending(), 1);

        let mut other = state("b", 11, 5);
        other["Players"][1]["PrimaryId"] = json!("Steam|77|0");
        t.handle("UpdateState", &other, 2, &["Steam|77|".to_owned()]);
        assert_eq!(t.pending(), 0);
    }

    #[test]
    fn linked_steam_and_epic_accounts_share_one_total() {
        let accounts = ["Steam|1|".to_owned(), "Epic|5|".to_owned()];
        let mut t = Tracker::new(Ledger { base: 100, ..Default::default() });
        let one = |t: &mut Tracker, guid: &str, id: &str, demos: u32| {
            let mut s = state(guid, 11, demos);
            s["Players"][1]["PrimaryId"] = json!(id);
            t.handle("UpdateState", &s, 1, &accounts);
            end(t, guid);
        };
        one(&mut t, "a", ME, 2);
        one(&mut t, "b", "Epic|5|0", 3);
        one(&mut t, "c", ME, 1);
        one(&mut t, "d", "Epic|5|0", 1);
        assert_eq!(t.ledger.total(), 107);
        assert_eq!((t.ledger.player_id.as_deref(), &t.ledger.linked_ids[..]), (Some(ME), &["Epic|5|0".to_owned()][..]));
        // Nobody of ours in the match: nothing to count.
        one(&mut t, "e", "Epic|6|0", 9);
        assert_eq!(t.ledger.total(), 107);
    }

    #[test]
    fn offers_a_choice_when_nobody_matches() {
        let mut t = Tracker::new(Ledger::default());
        send(&mut t, "UpdateState", state("a", 11, 2));
        // The question has to outlive the match, or it's never seen.
        send(&mut t, "MatchDestroyed", json!({ "MatchGuid": "a" }));
        assert_eq!(t.unidentified.len(), 2);
        let me = t.unidentified[1].clone();
        t.set_player(Some(me));
        send(&mut t, "UpdateState", state("a", 11, 2));
        assert_eq!(t.pending(), 2);
    }

    #[test]
    fn missing_playlist_is_held_for_a_decision() {
        let mut t = tracker(100);
        let mut s = state("a", 0, 3);
        s["Game"].as_object_mut().unwrap().remove("PlaylistId");
        send(&mut t, "UpdateState", s);
        end(&mut t, "a");
        assert_eq!(t.ledger.total(), 100);
        assert_eq!(t.ledger.entries[0].kind, Kind::Unknown);
    }

    #[test]
    fn silence_ends_the_match_on_screen() {
        let mut t = tracker(0);
        play(&mut t, "a", 11, 1);
        t.expire(105);
        assert!(t.in_match());
        t.expire(111);
        assert!(!t.in_match());
    }

    #[test]
    fn saves_only_when_something_changed() {
        let mut t = tracker(0);
        play(&mut t, "a", 11, 1);
        t.changed = false;
        send(&mut t, "UpdateState", state("a", 11, 1));
        assert!(!t.changed);
        send(&mut t, "UpdateState", state("a", 11, 2));
        assert!(t.changed);
    }

    #[test]
    fn thousands_of_matches_stay_quick() {
        let mut t = tracker(0);
        for i in 0..20_000 {
            let guid = format!("g{i}");
            send(&mut t, "MatchCreated", json!({ "MatchGuid": guid }));
            send(&mut t, "UpdateState", state(&guid, 11, 1));
            end(&mut t, &guid);
        }
        play(&mut t, "live", 11, 1);
        let start = std::time::Instant::now();
        for _ in 0..100 {
            send(&mut t, "UpdateState", state("live", 11, 1));
            assert_eq!(t.ledger.total(), 20_000);
        }
        // Ten seconds of play. Generous, for slow machines and debug builds.
        assert!(start.elapsed().as_millis() < 1000, "{:?}", start.elapsed());
    }
}
