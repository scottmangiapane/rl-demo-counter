# RL Demo Count

Your career demolition count, on screen in Rocket League. Windows only.

Enter your current count once. The app then watches Rocket League's official
[Stats API](https://www.rocketleague.com/en/developer/stats-api) and keeps its
own copy in step with your career stats. It does not touch the game process.

## Setup

1. Install and open the app, then enter Demolitions from your career stats.
2. Restart Rocket League if it was open.
3. Set Display Mode to Borderless. Nothing can draw over exclusive Fullscreen.

The app lives in the tray and starts when you sign in.

The counter sits under the boost gauge, sized to the game window so it lines
up the same at any resolution. Settings has eight other positions, set
separately for during and between matches, each with an X and Y offset for
custom HUD sizes or other overlays.

Your player is found from the Steam or Epic account signed in on this PC. If
that fails, the app asks which player you are once you've joined a match.

Linked Steam and Epic accounts share career stats, so the app counts matches
from one of each. A second account on the same platform isn't counted.

## What counts

| Match | Counted |
| --- | --- |
| Online match you finish, including new limited-time modes | Yes |
| Match you leave and don't rejoin | No |
| No contest | No |
| Private match | No, but you can switch one on |
| Offline, freeplay, training, workshop | No |
| Replay from match history | No |

Demos show right away, then drop off again if you leave the match early.
Any match can be switched on or off by hand. Editing the total changes the
number and nothing else: matches keep their switches, and flipping one adds or
removes that match's demos.

**Private matches:** Psyonix describes career stats as coming from online play
and doesn't mention private matches either way, so they are listed but not
counted.

**Exterminations** aren't tracked. The API sends them only as one-off events,
with no running count, so a missed event could never be recovered.

## How it stays right

- The API reports demos per match, so each match is stored as a final number
  rather than counted up. Reconnects and restarts can't double count.
- Game updates can switch the Stats API back off. The app checks for that
  whenever the game is closed and switches it back on.
- Matches played while the app is closed, or on another device, are missed.
  Edit the count to correct for them.

Data is in `%APPDATA%\com.scottmangiapane.rldemocount`: `demo-count.json` is
the count, and `events.jsonl` is a log for working out why a count is off.

## Development

```sh
npm install
npm run tauri dev
npm run simulate            # a fake Rocket League; `-- 4` runs it 4x faster
(cd src-tauri && cargo test)
npm run tauri build         # on Windows, makes the installer
```

On macOS, stand in for the game window and account with
`RL_DEMO_RECT=0,0,1920,1080` and `RL_DEMO_ACCOUNT='Steam|76561190000000001|'`.
Set `RL_DEMO_DATA` to a folder to keep test data apart from real data.

On Windows the app looks up your real Steam or Epic account, so give the
simulator that id in `RL_DEMO_ACCOUNT` (same format). If Rocket League is open
it holds the port: set `PORT` for the simulator and `RL_DEMO_PORT` for the app.

To build the Windows installer from macOS, install `llvm`, `makensis`,
`cargo-xwin` and rustup's `x86_64-pc-windows-msvc` target and `llvm-tools`, then:

```sh
npm run tauri build -- --runner cargo-xwin --target x86_64-pc-windows-msvc
```

`src-tauri/src/tracker.rs` holds the counting rules and their tests.
