import { type AppState, type Match, type Settings, format, native, run, watch } from "./state";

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
  if (s.exclusive) out.push(notice("The overlay can't draw over Fullscreen. In Rocket League, go to Settings > Video and set Display Mode to Borderless."));
  return out;
}

function outcome(m: Match): string {
  if (m.live) return "In progress";
  if (m.settled) return "In the total you entered";
  if (m.counted) return "Counted";
  if (m.kind === "private") return "Private, not counted";
  if (m.status === "unfinished") return "Left early, not counted";
  if (m.status === "noContest") return "No contest, not counted";
  if (m.kind === "unknown") return "Unknown playlist, not counted";
  return "Not counted";
}

function matchRow(m: Match): HTMLElement {
  const li = el("li", "", m.counted || m.live || m.settled ? "row" : "row skipped");
  const when = new Date(m.startedAt * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
  const name = m.kind === "private" ? "Private match" : (PLAYLISTS[m.playlist ?? -1] ?? "Online match");
  const text = el("span");
  text.append(name, el("small", `${when} · ${outcome(m)}`));
  const demos = el("span", String(m.demos), "demos");
  demos.setAttribute("aria-label", `${m.demos} ${m.demos === 1 ? "demo" : "demos"}`);
  li.append(demos, text);
  if (!m.live && !m.settled && m.demos > 0) {
    const b = el("button", m.counted ? "Don't count" : "Count");
    b.onclick = () => void run("set_counted", { id: m.id, counted: !m.counted });
    li.append(b);
  }
  return li;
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
        : "Click the number to correct it.";
  }
  $("total-label").textContent = s.setupDone ? "Career demos" : "How many career demos do you have?";
  $("save-total").hidden = s.setupDone && !editing;
  $("cancel-total").hidden = !s.setupDone || !editing;
  $("save-total").textContent = s.setupDone ? "Save" : "Start";
  $("status").className = s.connected ? "on" : "";
  $("status").textContent = s.connected ? "Connected to Rocket League" : "Waiting for Rocket League";

  for (const input of document.querySelectorAll<Control>("[data-setting]")) {
    if (input === document.activeElement && input.type === "range") continue;
    const value = s.settings[input.dataset.setting as keyof Settings];
    if (input instanceof HTMLInputElement && input.type === "checkbox") input.checked = Boolean(value);
    else input.value = String(value);
    showPercent(input);
  }
  $("player").textContent = s.playerName ?? "Found in your next online match";
  $<HTMLButtonElement>("forget").hidden = s.playerName === null;

  redraw("notices", [s.saveError, s.unidentified, s.configError, s.configFound, s.restartGame, s.connected, s.gameRunning, s.exclusive], () => notices(s));
  redraw("matches", s.matches, () =>
    s.matches.length > 0 ? s.matches.map(matchRow) : [el("li", "Your next online match will show up here.", "row empty")],
  );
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
    const value =
      input instanceof HTMLSelectElement ? input.value : input.type === "checkbox" ? input.checked : Number(input.value);
    state.settings = { ...state.settings, [input.dataset.setting!]: value };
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

void watch(render);
