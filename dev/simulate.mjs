// Pretends to be Rocket League's Stats API: `npm run simulate [-- speed]`.
// Plays one of each kind of match, then exits. With a starting count of 1000,
// the app should end on 1008 (1015 with private matches included).
import { createServer } from "node:net";

const speed = Number(process.argv[2] ?? 1);
const port = Number(process.env.PORT ?? 49123);
const wait = (ms) => new Promise((r) => setTimeout(r, ms / speed));
const ME = `${process.env.RL_DEMO_ACCOUNT ?? "Steam|76561190000000001|"}0`;
let socket;

function send(Event, data) {
  // The real API double-encodes Data, and TCP splits wherever it likes.
  const bytes = Buffer.from(JSON.stringify({ Event, Data: JSON.stringify(data) }));
  const cut = Math.floor(Math.random() * bytes.length);
  socket.write(bytes.subarray(0, cut));
  socket.write(bytes.subarray(cut));
}

const tick = (guid, playlist, demos, game = {}) =>
  send("UpdateState", {
    MatchGuid: guid,
    Players: [
      { Name: "Opponent", PrimaryId: "Epic|0123456789abcdef0123456789abcdef|0", TeamNum: 1, Demos: 4 },
      { Name: "Simulated", PrimaryId: ME, TeamNum: 0, Demos: demos },
    ],
    Game: { PlaylistId: playlist, bReplay: false, bHasWinner: false, ...game },
  });

async function match(label, guid, playlist, demos, ending) {
  console.log(`${label}: ${demos} demos`);
  send("MatchCreated", { MatchGuid: guid });
  send("MatchInitialized", { MatchGuid: guid });
  for (let d = 0; d <= demos; d++) {
    for (let i = 0; i < 10; i++) {
      tick(guid, playlist, d);
      await wait(100);
    }
  }
  if (ending !== "leave") {
    send("MatchEnded", { MatchGuid: guid, WinnerTeamNum: ending === "no contest" ? -1 : 0 });
    for (let i = 0; i < 10; i++) {
      tick(guid, playlist, demos, { bHasWinner: ending !== "no contest" });
      await wait(100);
    }
    send("PodiumStart", { MatchGuid: guid });
  }
  send("MatchDestroyed", { MatchGuid: guid });
  await wait(1500);
}

const server = createServer(async (s) => {
  if (socket) return s.destroy();
  socket = s;
  s.on("error", () => process.exit(1));
  await wait(1000);
  await match("Ranked 2v2, finished (counts)", "A1", 11, 3);
  await match("Casual 3v3, left early (doesn't)", "B2", 3, 2, "leave");
  await match("Private match (only if included)", "C3", 6, 7);
  await match("Freeplay (doesn't)", "", 9, 4, "leave");
  await match("Ranked 1v1, no contest (doesn't)", "D4", 10, 1, "no contest");
  send("ReplayCreated", { MatchGuid: "A1" });
  await match("Watching a replay (doesn't)", "A1", 11, 3);
  await match("New limited-time mode, finished (counts)", "E5", 99, 5);
  console.log("Done");
  s.end();
  server.close();
});
server.listen(port, "127.0.0.1", () => console.log(`Listening on ${port}`));
