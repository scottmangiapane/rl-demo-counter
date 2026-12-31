import { type AppState, type Match, format, native, olderMatches, run, watch } from "./state";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const totalInput = $<HTMLInputElement>("total");
const hint = $("total-hint");
let state: AppState;
let editing = false;

type Control = HTMLInputElement | HTMLSelectElement;

const PLAYLISTS: Record<number, string> = {
  1: "Casual 1v1", 2: "Casual 2v2", 3: "Casual 3v3", 4: "Casual 4v4", 6: "Private match",
  10: "Ranked 1v1", 11: "Ranked 2v2", 13: "Ranked 3v3", 22: "Tournament", 27: "Ranked Hoops",
  28: "Ranked Rumble", 29: "Ranked Dropshot", 30: "Ranked Snow Day", 34: "Tournament",
};

function el<K extends keyof HTMLElementTagNameMap>(tag: K, text = "", className = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.textContent = text;
  node.className = className;
  return node;
}

function notice(text: string): HTMLElement {
  const box = el("div", "", "notice");
  box.append(el("p", text));
  return box;
}

function notices(s: AppState): HTMLElement[] {
  const out: HTMLElement[] = [];
  if (s.saveError) out.push(notice(`Your count couldn't be saved: ${s.saveError}`));
  if (s.unidentified.length > 0) {
    const box = notice("Which player are you? Demos aren't being counted until you choose.");
    const choices = el("div", "", "choices");
    for (const p of s.unidentified) {
      const b = el("button", p.name || p.id);
      b.onclick = () => void run("set_player", { id: p.id });
      choices.append(b);
    }
    box.append(choices);
    out.push(box);
  }
  if (s.configError && !s.connected) out.push(notice(`Couldn't turn on Rocket League's Stats API. ${s.configError}`));
  else if (s.configFound === false && !s.connected) out.push(notice("Rocket League wasn't found on this PC. Start it once, then reopen this app."));
  if (s.restartGame && !s.connected) out.push(notice("Restart Rocket League to start counting. Its Stats API was just turned on."));
  else if (s.gameRunning && !s.connected) out.push(notice("Rocket League is open but not connected yet. If this doesn't clear in a minute, restart the game."));
  if (s.exclusive) out.push(notice("The overlay is hidden because Rocket League is in Fullscreen. In the game, go to Settings > Video and set Display Mode to Borderless."));
  return out;
}

/** Why a match isn't counted, when that isn't the player's own doing. */
function reason(m: Match): string {
  if (m.live) return "Playing now";
  if (m.counted || m.countedOverride !== null || m.kind === "private") return "";
  if (m.status === "unfinished") return "Left early";
  if (m.status === "noContest") return "No contest";
  return "Unknown mode";
}

function matchRow(m: Match): HTMLElement {
  const row = el("div", "", m.counted || m.live ? "match" : "match skipped");
  const name = m.kind === "private" ? "Private match" : (PLAYLISTS[m.playlist ?? -1] ?? "Online");
  const time = new Date(m.startedAt * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  const text = el("span", name);
  text.append(el("small", [time, reason(m)].filter(Boolean).join(" · ")));
  row.append(text, el("span", String(m.demos), "demos"));
  if (m.live) {
    row.append(el("span", "–", "live"));
  } else {
    const input = el("input");
    input.type = "checkbox";
    input.setAttribute("role", "switch");
    input.setAttribute("aria-label", `Count ${m.demos} demos from ${name}, ${time}`);
    input.checked = m.counted;
    input.onchange = () => {
      const counted = input.checked;
      matches.set(m.id, { ...m, counted, countedOverride: counted });
      void run("set_counted", { id: m.id, counted });
    };
    row.append(input);
  }
  return row;
}

function dayName(t: number): string {
  const date = new Date(t * 1000);
  const days = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(date).setHours(0, 0, 0, 0)) / 86_400_000);
  if (days === 0) return "Today";
  if (days === 1) return "Yesterday";
  const year = date.getFullYear() === new Date().getFullYear() ? undefined : "numeric";
  return date.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric", year });
}

/**
 * Every match loaded so far, by id. The newest page arrives with each state
 * and older ones are fetched while scrolling, so a career of thousands costs
 * nothing until it's looked at. Rows are only rebuilt when they change.
 */
const matches = new Map<number, Match>();
const rows = new Map<number, { key: string; node: HTMLElement }>();
let loading = false;

function showMatches(latest: Match[]): void {
  for (const m of latest) matches.set(m.id, m);
  const list = $("matches");
  $("columns").hidden = matches.size === 0;
  if (matches.size === 0) {
    if (!list.firstChild) list.append(el("div", "Your next online match will show up here.", "card empty"));
    return;
  }
  const nodes: HTMLElement[] = [];
  let day = "";
  let changed = false;
  for (const m of [...matches.values()].sort((a, b) => b.id - a.id)) {
    const name = dayName(m.startedAt);
    if (name !== day) nodes.push(el("div", (day = name), "day"));
    const key = JSON.stringify(m);
    let row = rows.get(m.id);
    if (row?.key !== key) {
      const old = row?.node;
      row = { key, node: matchRow(m) };
      rows.set(m.id, row);
      // Swap in place so keyboard focus and scrolling survive.
      if (old?.isConnected) {
        const focused = old.contains(document.activeElement);
        old.replaceWith(row.node);
        if (focused) row.node.querySelector("input")?.focus();
      } else changed = true;
    }
    nodes.push(row.node);
  }
  const days = [...list.querySelectorAll(".day")].map((d) => d.textContent).join();
  if (changed || days !== nodes.filter((n) => n.className === "day").map((d) => d.textContent).join()) {
    list.replaceChildren(...nodes);
  }
}

async function loadOlder(): Promise<void> {
  if (loading || matches.size === 0) return;
  const oldest = Math.min(...matches.keys());
  loading = true;
  try {
    const older = await olderMatches(oldest);
    if (older.length === 0) return;
    showMatches(older);
  } finally {
    loading = false;
  }
  // Still in view, as on a tall window: the observer won't fire again.
  const main = document.querySelector("main")!;
  if (!$("matches-panel").hidden && main.scrollHeight - main.scrollTop < main.clientHeight + 600) void loadOlder();
}

/** Rebuild a list only when its content changed, so focus and clicks survive. */
const drawn = new Map<string, string>();
function redraw(id: string, key: unknown, build: () => HTMLElement[]): void {
  const k = JSON.stringify(key);
  if (drawn.get(id) === k) return;
  drawn.set(id, k);
  $(id).replaceChildren(...build());
}

function render(s: AppState): void {
  state = s;
  $("setup-rest").hidden = !s.setupDone;
  document.body.classList.toggle("setup", !s.setupDone);
  document.body.classList.toggle("editing", editing);
  if (!editing) {
    totalInput.value = s.setupDone ? format(s.total) : "";
    hint.className = s.setupDone && s.pending > 0 ? "live" : "";
    hint.textContent = !s.setupDone
      ? "Copy Demolitions from your career stats in Rocket League."
      : s.pending > 0
        ? `Includes ${s.pending} from this match, kept if you finish it.`
        : "";
  }
  $("total-label").textContent = s.setupDone ? "Career demos" : "How many career demos do you have?";
  $("edit-total").hidden = !s.setupDone || editing;
  $("save-total").hidden = s.setupDone && !editing;
  $("cancel-total").hidden = !s.setupDone || !editing;
  $("save-total").textContent = s.setupDone ? "Save" : "Start";
  $("status").className = s.connected ? "on" : "";
  $("status").textContent = s.connected ? "Connected to Rocket League" : "Waiting for Rocket League";

  for (const input of document.querySelectorAll<Control>("[data-setting]")) {
    if (input === document.activeElement && (input.type === "range" || input.type === "number")) continue;
    const value = setting(s.settings, input);
    if (input instanceof HTMLInputElement && input.type === "checkbox") input.checked = Boolean(value);
    else input.value = String(value);
    showPercent(input);
  }
  $("player").textContent = s.playerName ?? "Found in your next online match";
  $<HTMLButtonElement>("forget").hidden = s.playerName === null;

  redraw("notices", [s.saveError, s.unidentified, s.configError, s.configFound, s.restartGame, s.connected, s.gameRunning, s.exclusive], () => notices(s));
  for (const row of document.querySelectorAll<HTMLElement>("[data-needs]")) {
    row.hidden = !s.settings[row.dataset.needs as "showInMatch" | "showBetween"];
  }
  showMatches(s.matches);
}

/** Finds a setting by its `data-setting` path, like `inMatch.position`. */
function locate(settings: object, input: Control): [Record<string, unknown>, string] {
  const path = input.dataset.setting!.split(".");
  const key = path.pop()!;
  return [path.reduce((o, k) => o[k] as Record<string, unknown>, settings as Record<string, unknown>), key];
}

function setting(settings: object, input: Control): unknown {
  const [parent, key] = locate(settings, input);
  return parent[key];
}

function showPercent(input: Control): void {
  if (input.type === "range") input.nextElementSibling!.textContent = `${Math.round(Number(input.value) * 100)}%`;
}

function stopEditing(): void {
  editing = false;
  totalInput.blur();
  render(state);
}

// Edited as the confirmed total: demos from a match in progress are added on
// top by the backend, so they mustn't be saved into it.
totalInput.addEventListener("focus", () => {
  if (editing || !state) return;
  editing = true;
  if (state.setupDone) totalInput.value = format(state.total - state.pending);
  hint.className = "";
  hint.textContent = state.setupDone
    ? "Enter Demolitions from your career stats."
    : "Copy Demolitions from your career stats in Rocket League.";
  render(state);
  totalInput.select();
});
totalInput.addEventListener("blur", () => {
  // Clicked in and out again without changing anything.
  if (editing && state.setupDone && totalInput.value === format(state.total - state.pending)) stopEditing();
});
totalInput.addEventListener("keydown", (e) => {
  if (e.key === "Escape") stopEditing();
});
$("edit-total").addEventListener("click", () => totalInput.focus());
$("cancel-total").addEventListener("click", stopEditing);
$("total-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const digits = totalInput.value.replace(/[\s,.]/g, "");
  if (!/^\d{1,9}$/.test(digits)) {
    hint.className = "error";
    hint.textContent = "Enter a whole number, like 12345.";
    return;
  }
  void run("set_total", { total: Number(digits) }).then(stopEditing);
});

for (const input of document.querySelectorAll<Control>("[data-setting]")) {
  input.addEventListener("input", () => {
    showPercent(input);
    // Half-typed numbers, like a lone minus sign, read as empty.
    if (input.type === "number" && input.value === "") return;
    const value =
      input instanceof HTMLSelectElement ? input.value : input.type === "checkbox" ? input.checked : Number(input.value);
    state.settings = structuredClone(state.settings);
    const [parent, key] = locate(state.settings, input);
    parent[key] = value;
    void run("set_settings", { settings: state.settings });
  });
}
$("forget").addEventListener("click", () => void run("set_player", { id: null }));

const TABS = ["matches", "settings"] as const;
function selectTab(name: (typeof TABS)[number]): void {
  for (const t of TABS) {
    const tab = $<HTMLButtonElement>(`tab-${t}`);
    tab.ariaSelected = String(t === name);
    tab.tabIndex = t === name ? 0 : -1;
    $(`${t}-panel`).hidden = t !== name;
  }
}
for (const [i, t] of TABS.entries()) {
  const tab = $(`tab-${t}`);
  tab.addEventListener("click", () => selectTab(t));
  tab.addEventListener("keydown", (e) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    const other = TABS[1 - i]!;
    selectTab(other);
    $(`tab-${other}`).focus();
  });
}
selectTab(!native && location.hash === "#settings" ? "settings" : "matches");

// A browser's right-click menu has no place in an app window.
if (native) {
  document.addEventListener("contextmenu", (e) => {
    if (e.target !== totalInput) e.preventDefault();
  });
}

// Leaving a number field shows what was really saved, if it was out of range.
document.addEventListener("focusout", (e) => {
  if (e.target instanceof HTMLInputElement && e.target.type === "number") setTimeout(() => render(state));
});

new IntersectionObserver((entries) => {
  if (entries.some((e) => e.isIntersecting)) void loadOlder();
}, { root: document.querySelector("main"), rootMargin: "600px" }).observe($("more"));

void watch(render);
