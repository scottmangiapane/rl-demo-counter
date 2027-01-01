# RL Demo Counter

Your career demolition count, on screen in Rocket League. Windows only.

Enter your current count once. The app then follows Rocket League's official
[Stats API](https://www.rocketleague.com/en/developer/stats-api) and keeps its
own copy in step with your career stats.

It works with Easy Anti-Cheat on. Nothing is injected into the game: the counter
is an ordinary window on top of it, fed by the Stats API.

<p>
  <img src="docs/in-game.jpg" width="49%" alt="The counter at the bottom of the screen while playing" />
  <img src="docs/scoreboard.jpg" width="49%" alt="The counter under the scoreboard" />
  <img src="docs/above-boost.jpg" width="49%" alt="The counter above the boost gauge" />
  <img src="docs/menu.jpg" width="49%" alt="The counter in the main menu" />
</p>

![The app's list of matches and its settings](docs/app.png)

## Setup

1. Install the [latest release](https://github.com/scottmangiapane/rl-demo-counter/releases/latest).
   It isn't signed, so Windows may ask you to confirm: More info > Run anyway.
2. Enter Demolitions from your career stats.
3. Restart Rocket League if it was open.
4. Set Display Mode to Borderless. Nothing can draw over exclusive Fullscreen.

The app lives in the tray and starts when you sign in. The counter can go in
seven places, chosen separately for during and between matches, each with an
offset for custom HUD sizes or other overlays.

You are recognized by the Steam or Epic account signed in on this PC. If that
fails, the app asks which player you are. Linked Steam and Epic accounts share
career stats, so one of each is counted.

## Why you enter your count

The Stats API doesn't share career totals. It only reports how many demos each
player has in the match being played. So the app starts from the number you give
it and adds each match as you play.

The app also shows about how long opponents have waited to respawn. That is 3
seconds per demo, the default respawn time, because the API doesn't show when an
opponent is back. Goals cut some waits short, so the real time is a little less.

## What counts

| Match | Counted |
| --- | --- |
| Online match you finish, including limited-time modes | Yes |
| Match you leave and don't rejoin | No |
| No contest | No |
| Private match | No, see below |
| Offline, freeplay, training, workshop | No |
| Replay from match history | No |

Demos show right away, then drop off again if you leave the match early. Any
match can be switched on or off by hand, which adds or removes its demos.
Editing the total changes only the total.

- **Private matches** are listed but off. Psyonix describes career stats as
  coming from online play and doesn't mention private matches either way.
- **Exterminations** aren't tracked. The API has no running count of them, so a
  missed one could never be recovered.
- **Matches played while the app is closed**, or on another device, are missed.
  Edit the total to correct for them.

## Your data

Everything is in `%APPDATA%\com.scottmangiapane.rldemocount`: the count in
`demo-count.json`, and a log for working out why a count is off in
`events.jsonl`.

The Stats API is off by default, so the app sets `PacketSendRate` in the
game's `TAStatsAPI.ini` or `DefaultStatsAPI.ini`, and does so again when an
update resets it. The original is kept beside it as `.ini.bak`.

## Development

Needs [Node](https://nodejs.org) and [Rust](https://rustup.rs) on Windows.

```sh
npm install
npm run tauri dev
npm run simulate                    # a fake Rocket League; `-- 4` is 4x faster
npm run dev                         # just the interface, with sample data
cd src-tauri && cargo test
```

Set `RL_DEMO_DATA` to a folder to keep test data apart from your own. Rocket
League holds the port while it's open, so to run both, set `PORT` for the
simulator and `RL_DEMO_PORT` for the app.

| Where | What |
| --- | --- |
| `src-tauri/src/tracker.rs` | The counting rules, with no I/O |
| `src-tauri/src/stats_api.rs` | Listens to the game |
| `src-tauri/src/config.rs` | Keeps the Stats API switched on |
| `src-tauri/src/launchers/` | Finds accounts and installs from Steam and Epic |
| `src-tauri/src/overlay.rs` | Places the counter over the game |
| `src-tauri/src/state.rs` | What both windows draw |
| `src/` | The settings window and the overlay |

### Releasing

GitHub tests and builds every push to `main`. To publish a release, change
`version` in `src-tauri/Cargo.toml` and push.

## Credits

Began with ideas from [rl-stats-overlay](https://github.com/kevindjf/rl-stats-overlay)
by kevindjf. The counter uses [Chakra Petch](https://github.com/cadsondemak/Chakra-Petch),
under the SIL Open Font License 1.1.

Not affiliated with Psyonix or Epic Games.
