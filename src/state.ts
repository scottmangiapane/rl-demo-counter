import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface Spot {
  position: string;
  x: number;
  y: number;
}

export interface Settings {
  showInMatch: boolean;
  showBetween: boolean;
  opacity: number;
  scale: number;
  startAtLogin: boolean;
  inMatch: Spot;
  between: Spot;
}

export interface Match {
  id: number;
  startedAt: number;
  kind: "online" | "private" | "offline" | "unknown";
  playlist: number | null;
  demos: number;
  status: "unfinished" | "finished" | "noContest";
  counted: boolean;
  countedOverride: boolean | null;
  live: boolean;
}

export interface AppState {
  total: number;
  pending: number;
  inMatch: boolean;
  visible: boolean;
  align: "left" | "center" | "right";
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
export const native = "__TAURI_INTERNALS__" in window;

function sampleMatch(id: number): Match {
  const n = 5000 - id;
  const live = n === 0;
  const kind = n % 9 === 4 ? "private" : "online";
  const status = live || n % 7 === 3 ? "unfinished" : "finished";
  return {
    id, kind, status, live, playlist: [11, 13, 2, 10, 34][id % 5]!, demos: (id * 7) % 9,
    startedAt: Math.floor(Date.now() / 1000) - n * 5400, counted: kind === "online" && status === "finished", countedOverride: null,
  };
}

const sample: AppState = {
  total: 12345, pending: 2, inMatch: true, visible: true, align: "center", setupDone: true,
  settings: { showInMatch: true, showBetween: true, opacity: 0.75, scale: 1, startAtLogin: true, inMatch: { position: "underBoost", x: 0, y: 0 }, between: { position: "topRight", x: 0, y: 1.5 } },
  connected: true, gameRunning: true, exclusive: false, configFound: true, configError: null, saveError: null, restartGame: false,
  playerName: "Player", unidentified: [],
  matches: Array.from({ length: 50 }, (_, i) => sampleMatch(5000 - i)),
};

let draw: (s: AppState) => void = () => {};

export async function watch(render: (s: AppState) => void): Promise<void> {
  draw = render;
  if (!native) {
    const overrides = new URLSearchParams(location.search).get("state");
    render({ ...sample, ...(overrides ? JSON.parse(overrides) : {}) });
    return;
  }
  await listen<AppState>("state", (e) => render(e.payload));
  render(await invoke<AppState>("get_state"));
}

export async function olderMatches(before: number): Promise<Match[]> {
  if (native) return invoke("older_matches", { before });
  return Array.from({ length: Math.min(50, before) }, (_, i) => sampleMatch(before - 1 - i));
}

/** Runs a command, then redraws from the result without waiting for a push. */
export async function run(command: string, args: Record<string, unknown> = {}): Promise<void> {
  if (!native) return;
  await invoke(command, args);
  draw(await invoke<AppState>("get_state"));
}

export const format = new Intl.NumberFormat("en-US").format;
