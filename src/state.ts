import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Slot = "main" | "between";

export interface Settings {
  showInMatch: boolean;
  showBetween: boolean;
  opacity: number;
  scale: number;
  includePrivate: boolean;
  startAtLogin: boolean;
  spot: unknown;
  betweenSpot: unknown | null;
}

export interface Match {
  id: number;
  startedAt: number;
  kind: "online" | "private" | "offline" | "unknown";
  playlist: number | null;
  demos: number;
  status: "unfinished" | "finished" | "noContest";
  settled: boolean;
  counted: boolean;
  live: boolean;
}

export interface AppState {
  total: number;
  pending: number;
  inMatch: boolean;
  visible: boolean;
  moving: Slot | null;
  toolbarBelow: boolean;
  setupDone: boolean;
  settings: Settings;
  connected: boolean;
  gameRunning: boolean;
  exclusive: boolean;
  configFound: boolean | null;
  configError: string | null;
  saveError: string | null;
  restartGame: boolean;
  playerName: string | null;
  unidentified: { id: string; name: string }[];
  matches: Match[];
}

/** Outside Tauri (plain `npm run dev` in a browser) there is no backend. */
const native = "__TAURI_INTERNALS__" in window;

const sample: AppState = {
  total: 12345, pending: 2, inMatch: true, visible: true, moving: null, toolbarBelow: false, setupDone: true,
  settings: { showInMatch: true, showBetween: true, opacity: 0.75, scale: 1, includePrivate: false, startAtLogin: true, spot: null, betweenSpot: null },
  connected: true, gameRunning: true, exclusive: false, configFound: true, configError: null, saveError: null, restartGame: false,
  playerName: "Player", unidentified: [],
  matches: [
    { id: 4, startedAt: 1798600000, kind: "online", playlist: 11, demos: 2, status: "unfinished", settled: false, counted: false, live: true },
    { id: 3, startedAt: 1798599000, kind: "online", playlist: 13, demos: 5, status: "finished", settled: false, counted: true, live: false },
    { id: 2, startedAt: 1798598000, kind: "private", playlist: 6, demos: 3, status: "finished", settled: false, counted: false, live: false },
    { id: 1, startedAt: 1798597000, kind: "online", playlist: 2, demos: 1, status: "unfinished", settled: false, counted: false, live: false },
  ],
};

export async function watch(render: (s: AppState) => void): Promise<void> {
  if (!native) {
    const overrides = new URLSearchParams(location.search).get("state");
    render({ ...sample, ...(overrides ? JSON.parse(overrides) : {}) });
    return;
  }
  await listen<AppState>("state", (e) => render(e.payload));
  render(await invoke<AppState>("get_state"));
}

/** Runs a command, then redraws from the result without waiting for a push. */
export async function run(command: string, args: Record<string, unknown> = {}): Promise<void> {
  if (native) await invoke(command, args);
}

export const format = new Intl.NumberFormat("en-US").format;
