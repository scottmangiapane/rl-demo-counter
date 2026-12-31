import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** Whether and where the overlay shows. */
export interface Placement {
  show: boolean;
  position: string;
  x: number;
  y: number;
}

export interface Settings {
  inMatch: Placement;
  between: Placement;
  opacity: number;
  scale: number;
  startAtLogin: boolean;
}

export interface Match {
  id: number;
  startedAt: number;
  kind: "online" | "private" | "unknown";
  playlist: number | null;
  demos: number;
  status: "unfinished" | "finished" | "noContest";
  counted: boolean;
  countedOverride: boolean | null;
  live: boolean;
}

/** Mirrors `View` in state.rs. */
export interface State {
  total: number;
  pending: number;
  inMatch: boolean;
  visible: boolean;
  align: "left" | "center" | "right";
  setupDone: boolean;
  settings: Settings;
  connected: boolean;
  gameRunning: boolean;
  fullscreen: boolean;
  configFound: boolean | null;
  configError: string | null;
  saveError: string | null;
  restartGame: boolean;
  playerName: string | null;
  unidentified: { id: string; name: string }[];
  matches: Match[];
}

// In a plain browser, `npm run dev` stands in for the app.
if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) await import("../dev/browser");

let draw: (state: State) => void;

const refresh = async () => draw(await invoke<State>("get_state"));

export async function watch(render: (state: State) => void): Promise<void> {
  draw = render;
  await listen<State>("state", (e) => render(e.payload));
  await refresh();
}

/** Runs a command and shows the result right away. */
export async function run(command: string, args: Record<string, unknown>): Promise<void> {
  await invoke(command, args);
  await refresh();
}

export const olderMatches = (before: number) => invoke<Match[]>("older_matches", { before });

export const format = new Intl.NumberFormat("en-US").format;
