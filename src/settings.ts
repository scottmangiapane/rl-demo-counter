import { format, run, type State, watch } from "./backend";
import { $ } from "./dom";
import { showMatches } from "./matches";
import { showNotices } from "./notices";
import { respawnWait } from "./respawn";

type Control = HTMLInputElement | HTMLSelectElement;

let state: State;

// --- Career total ---

const total = $<HTMLInputElement>("total");
let editing = false;
let invalid = false;

/** Leaves out demos from the match being played: the app adds those itself. */
const confirmed = () => (state.setupDone ? format(state.total - state.pending) : "");

function showTotal(): void {
  const { setupDone, pending } = state;
  document.body.classList.toggle("setup", !setupDone);
  document.body.classList.toggle("editing", editing);
  if (!editing) total.value = setupDone ? format(state.total) : "";

  $("total-label").textContent = setupDone ? "Career demos" : "How many career demos do you have?";
  $("save-total").textContent = setupDone ? "Save" : "Start";
  $("save-total").hidden = setupDone && !editing;
  $("edit-total").hidden = !setupDone || editing;
  $("cancel-total").hidden = !setupDone || !editing;

  const live = setupDone && !editing && pending > 0;
  const hint = $("total-hint");
  hint.className = invalid ? "error" : live ? "live" : "";
  if (invalid) hint.textContent = "Enter a whole number, like 12345.";
  else if (live) hint.textContent = `Includes ${pending} from this match, kept if you finish it.`;
  else if (editing || !setupDone) hint.textContent = "Copy Demolitions from your career stats in Rocket League.";
  else hint.textContent = respawnWait(state.total);
}

function edit(on: boolean): void {
  if (on === editing) return;
  editing = on;
  invalid = false;
  if (on) total.value = confirmed();
  showTotal();
  if (on) total.select();
  else total.blur();
}

total.addEventListener("focus", () => edit(true));
// Clicked in and out again without changing anything.
total.addEventListener("blur", () => {
  if (total.value === confirmed()) edit(false);
});
total.addEventListener("keydown", (e) => {
  if (e.key === "Escape") edit(false);
});
$("edit-total").addEventListener("click", () => total.focus());
$("cancel-total").addEventListener("click", () => edit(false));
$("total-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const digits = total.value.replace(/[\s,.]/g, "");
  invalid = !/^\d{1,9}$/.test(digits);
  if (invalid) showTotal();
  else void run("set_total", { total: Number(digits) }).then(() => edit(false));
});

// --- Settings ---

for (const section of document.querySelectorAll<HTMLElement>("[data-placement]")) {
  const card = $<HTMLTemplateElement>("placement").content.cloneNode(true) as DocumentFragment;
  for (const control of card.querySelectorAll<Control>("[name]")) control.name = `${section.dataset.placement}.${control.name}`;
  card.querySelector("small")!.textContent = section.dataset.hint!;
  section.append(card);
}

const controls = [...document.querySelectorAll<Control>("#settings-panel [name]")];

/** Finds the setting a control is named after, like `inMatch.position`. */
function locate(settings: object, control: Control): [Record<string, unknown>, string] {
  const path = control.name.split(".");
  const key = path.pop()!;
  return [path.reduce((o, k) => o[k] as Record<string, unknown>, settings as Record<string, unknown>), key];
}

function showPercent(control: Control): void {
  if (control.type === "range") control.nextElementSibling!.textContent = `${Math.round(Number(control.value) * 100)}%`;
}

function showSettings(): void {
  for (const control of controls) {
    // Never fight the player over the one being typed in or dragged.
    if (control === document.activeElement && (control.type === "range" || control.type === "number")) continue;
    const [parent, key] = locate(state.settings, control);
    if (control.type === "checkbox") (control as HTMLInputElement).checked = parent[key] as boolean;
    else control.value = String(parent[key]);
    showPercent(control);
  }
  for (const section of document.querySelectorAll<HTMLElement>("[data-placement]")) {
    const { show } = state.settings[section.dataset.placement as "inMatch" | "between"];
    for (const row of section.querySelectorAll<HTMLElement>(".row:not(:first-child)")) row.hidden = !show;
  }
  $("player").textContent = state.playerName ?? "Found in your next online match";
  $("forget").hidden = state.playerName === null;
}

for (const control of controls) {
  control.addEventListener("input", () => {
    showPercent(control);
    // Half-typed numbers, like a lone minus sign, read as empty.
    if (control.type === "number" && control.value === "") return;
    const [parent, key] = locate(state.settings, control);
    if (control.type === "checkbox") parent[key] = (control as HTMLInputElement).checked;
    else parent[key] = control instanceof HTMLSelectElement ? control.value : Number(control.value);
    void run("set_settings", { settings: state.settings });
  });
  // Shows what was really saved, if a number was out of range.
  control.addEventListener("blur", () => setTimeout(showSettings));
}
$("forget").addEventListener("click", () => void run("set_player", { id: null }));

// --- Tabs ---

const tabs = [...document.querySelectorAll<HTMLElement>("[role=tab]")];

function openTab(tab: HTMLElement): void {
  for (const t of tabs) {
    t.ariaSelected = String(t === tab);
    t.tabIndex = t === tab ? 0 : -1;
    $(t.getAttribute("aria-controls")!).hidden = t !== tab;
  }
}

for (const [i, tab] of tabs.entries()) {
  tab.addEventListener("click", () => openTab(tab));
  tab.addEventListener("keydown", (e) => {
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      const other = tabs[1 - i]!;
      openTab(other);
      other.focus();
    }
  });
}
openTab(tabs[0]!);

// A browser's right-click menu has no place in an app window.
document.addEventListener("contextmenu", (e) => {
  if (e.target !== total) e.preventDefault();
});

void watch((s) => {
  state = s;
  showTotal();
  $("status").className = s.connected ? "on" : "";
  $("status").textContent = s.connected ? "Connected to Rocket League" : "Waiting for Rocket League";
  showNotices(s);
  showMatches(s.matches);
  showSettings();
});
