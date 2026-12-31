// A stand-in for the app, so `npm run dev` works in a plain browser.
// `/settings.html?{"setupDone":false}` starts from a different state.
import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import type { Match, Settings, State } from "../src/backend";

const PAGE = 50;
const now = Math.floor(Date.now() / 1000);

// Newest first. The first is still being played.
const matches = Array.from({ length: 5000 }, (_, i): Match => {
  const kind = i % 9 === 4 ? "private" : "online";
  const status = i % 7 === 0 ? "unfinished" : "finished";
  return {
    id: 4999 - i, kind, status, live: i === 0, startedAt: now - i * 5400, demos: (i * 5 + 2) % 9,
    playlist: kind === "private" ? 6 : [11, 34, 10, 2][i % 4]!,
    counted: kind === "online" && status === "finished", countedOverride: null,
  };
});

const placement = { show: true, position: "bottomCenter", x: 0, y: 0 };
const state: State = {
  total: 12345, pending: 2, inMatch: true, visible: true, align: "center", setupDone: true,
  settings: { inMatch: { ...placement }, between: { ...placement }, opacity: 0.75, scale: 1, startAtLogin: true },
  connected: true, gameRunning: true, fullscreen: false, configFound: true, configError: null, saveError: null,
  restartGame: false, playerName: "Player", unidentified: [], matches: matches.slice(0, PAGE),
  ...JSON.parse(decodeURIComponent(location.search.slice(1)) || "{}"),
};

const commands: Record<string, (args: any) => unknown> = {
  get_state: () => structuredClone(state),
  older_matches: ({ before }: { before: number }) => matches.filter((m) => m.id < before).slice(0, PAGE),
  set_total: ({ total }: { total: number }) => Object.assign(state, { total: total + state.pending, setupDone: true }),
  set_settings: ({ settings }: { settings: Settings }) => Object.assign(state, { settings: structuredClone(settings) }),
  set_counted: ({ id, counted }: { id: number; counted: boolean }) => {
    const match = matches.find((m) => m.id === id)!;
    if (match.counted !== counted) state.total += counted ? match.demos : -match.demos;
    Object.assign(match, { counted, countedOverride: counted });
  },
  set_player: ({ id }: { id: string | null }) => {
    state.playerName = state.unidentified.find((p) => p.id === id)?.name ?? null;
    state.unidentified = [];
  },
};

mockIPC((command, args) => commands[command]?.(args), { shouldMockEvents: true });
Object.assign(window, { emitState: (change: Partial<State>) => emit("state", Object.assign(state, change)) });
