//! Listens to Rocket League's Stats API: JSON messages, one after another,
//! over a local TCP connection the game opens.

use crate::{
    config, launchers,
    state::{now, Core, Shared},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io::{self, BufReader, ErrorKind, Read},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    thread,
    time::Duration,
};

const RETRY: Duration = Duration::from_secs(2);
/// Silence is normal in menus, so this only prompts a check on the game.
const SILENCE: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
struct Message {
    #[serde(rename = "Event", default)]
    event: String,
    #[serde(rename = "Data", default)]
    data: Value,
}

impl Message {
    /// The game usually sends the data as JSON inside a string.
    fn data(self) -> Option<Value> {
        match self.data {
            Value::String(text) => serde_json::from_str(&text).ok(),
            data => Some(data),
        }
    }
}

/// Ends at the first thing that isn't JSON. Reconnecting is a clean start, and
/// the tracker picks the match back up.
fn messages(stream: impl Read) -> impl Iterator<Item = (String, Value)> {
    serde_json::Deserializer::from_reader(BufReader::new(stream))
        .into_iter::<Message>()
        .map_while(Result::ok)
        .filter_map(|m| Some((m.event.clone(), m.data()?)))
}

/// Quitting the game doesn't always close the connection, so a quiet one ends
/// when the game is gone.
struct GameStream<'a> {
    socket: TcpStream,
    shared: &'a Shared,
}

impl Read for GameStream<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.socket.read(buf) {
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if !self.shared.lock().game.running {
                        return Ok(0);
                    }
                }
                result => return result,
            }
        }
    }
}

pub fn run(shared: Shared) {
    // Lets the simulator run while the real game has the port.
    let custom = std::env::var("RL_DEMO_PORT").ok().and_then(|p| p.parse().ok());
    loop {
        let configured = shared.lock().config.as_ref().map_or(config::DEFAULT_PORT, |c| c.port);
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, custom.unwrap_or(configured)));
        if let Ok(socket) = TcpStream::connect_timeout(&address, Duration::from_secs(1)) {
            listen(socket, &shared);
        }
        thread::sleep(RETRY);
    }
}

fn listen(socket: TcpStream, shared: &Shared) {
    let _ = socket.set_read_timeout(Some(SILENCE));
    let accounts = launchers::accounts();
    {
        let mut core = shared.lock();
        core.connected = true;
        core.restart_game = false;
        core.log("connected", Value::Null);
    }
    for (event, data) in messages(GameStream { socket, shared }) {
        receive(&mut shared.lock(), &event, &data, &accounts);
    }
    let mut core = shared.lock();
    core.connected = false;
    core.tracker.disconnected();
    core.save();
    core.log("disconnected", Value::Null);
}

fn receive(core: &mut Core, event: &str, data: &Value, accounts: &[String]) {
    let entry = core.tracker.current_entry().cloned();
    let identified = core.tracker.unidentified.is_empty();
    core.tracker.handle(event, data, now(), accounts);

    if matches!(event, "MatchCreated" | "MatchEnded" | "MatchDestroyed" | "PodiumStart" | "ReplayCreated") {
        core.log(event, json!({ "guid": data["MatchGuid"], "winner": data["WinnerTeamNum"] }));
    }
    if identified && !core.tracker.unidentified.is_empty() {
        let players = core.tracker.unidentified.len();
        core.log("player not identified", json!({ "players": players, "accounts": accounts }));
    }
    if core.tracker.current_entry() != entry.as_ref() {
        core.log("match", json!(core.tracker.current_entry()));
    }
    if core.tracker.changed {
        core.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hands over a few bytes at a time, as TCP may.
    struct Trickle<'a>(&'a [u8], usize);

    impl Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.1.min(buf.len());
            self.0.read(&mut buf[..n])
        }
    }

    #[test]
    fn reads_messages_however_they_are_split() {
        let bytes =
            r#"{"Event":"A","Data":{"Name":"Zoë }{"}} {"Event":"B","Data":"{\"x\":1}"}{"Event":"C"}"#.as_bytes();
        for size in 1..=bytes.len() {
            let got: Vec<_> = messages(Trickle(bytes, size)).collect();
            let want = [
                ("A".to_owned(), json!({ "Name": "Zoë }{" })),
                ("B".to_owned(), json!({ "x": 1 })),
                ("C".to_owned(), Value::Null),
            ];
            assert_eq!(got, want, "{size} bytes at a time");
        }
    }

    #[test]
    fn skips_bad_data_and_stops_at_garbage() {
        let bytes = br#"{"Event":"A","Data":"nope"}{"Event":"B","Data":{}}oops{"Event":"C","Data":{}}"#;
        let got: Vec<_> = messages(&bytes[..]).map(|(event, _)| event).collect();
        assert_eq!(got, ["B"]);
    }
}
