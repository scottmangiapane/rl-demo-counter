import { type Match, olderMatches, run } from "./backend";
import { $, el } from "./dom";

const PLAYLISTS: Record<number, string> = {
  1: "Casual 1v1", 2: "Casual 2v2", 3: "Casual 3v3", 4: "Casual 4v4", 6: "Private match",
  10: "Ranked 1v1", 11: "Ranked 2v2", 13: "Ranked 3v3", 22: "Tournament", 27: "Ranked Hoops",
  28: "Ranked Rumble", 29: "Ranked Dropshot", 30: "Ranked Snow Day", 34: "Tournament",
};

/** Why a match isn't counted, when that isn't the player's own doing. */
function reason(m: Match): string {
  if (m.live) return "Playing now";
  if (m.counted || m.countedOverride !== null || m.kind === "private") return "";
  if (m.status === "unfinished") return "Left early";
  if (m.status === "noContest") return "No contest";
  return "Unknown mode";
}

/** One match, redrawn in place so keyboard focus and scrolling survive. */
class Row {
  private drawn = "";
  private readonly name = el("span");
  private readonly note = el("small");
  private readonly demos = el("span", "demos");
  private readonly counted = el("input");
  private readonly live = el("span", "", "–");
  readonly node = el("div", "row match", el("span", "", this.name, this.note), this.demos, this.counted, this.live);

  constructor(match: Match) {
    this.counted.type = "checkbox";
    this.counted.setAttribute("role", "switch");
    this.counted.onchange = () => void run("set_counted", { id: match.id, counted: this.counted.checked });
    this.draw(match);
  }

  draw(m: Match): void {
    const key = JSON.stringify(m);
    if (key === this.drawn) return;
    this.drawn = key;
    const name = PLAYLISTS[m.playlist ?? -1] ?? "Online";
    const time = new Date(m.startedAt * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
    this.name.textContent = name;
    this.note.textContent = [time, reason(m)].filter(Boolean).join(" · ");
    this.demos.textContent = String(m.demos);
    this.counted.checked = m.counted;
    this.counted.ariaLabel = `Count ${m.demos} demos from ${name}, ${time}`;
    this.counted.hidden = m.live;
    this.live.hidden = !m.live;
    this.node.classList.toggle("skipped", !m.counted && !m.live);
  }
}

const list = $("matches");
const scroller = $("panels");
/** Every match loaded so far. The rest are fetched while scrolling, so a career of thousands costs nothing until it's looked at. */
const rows = new Map<number, Row>();
let newest = -1;
let oldest = Infinity;

/** The card for a match's day, at the end of the list the match belongs on. */
function dayCard(m: Match, end: "prepend" | "append"): Element {
  const day = new Date(m.startedAt * 1000).toDateString();
  let group = (end === "prepend" ? list.firstElementChild : list.lastElementChild) as HTMLElement | null;
  if (group?.dataset.day !== day) {
    group = el("section", "", el("h2"), el("div", "card"));
    group.dataset.day = day;
    list[end](group);
  }
  return group.lastElementChild!;
}

function add(m: Match, end: "prepend" | "append"): void {
  const row = new Row(m);
  rows.set(m.id, row);
  dayCard(m, end)[end](row.node);
  newest = Math.max(newest, m.id);
  oldest = Math.min(oldest, m.id);
}

function dayName(day: string): string {
  const date = new Date(day);
  const today = new Date();
  const days = Math.round((today.setHours(0, 0, 0, 0) - date.getTime()) / 86_400_000);
  if (days === 0) return "Today";
  if (days === 1) return "Yesterday";
  const year = date.getFullYear() === today.getFullYear() ? undefined : "numeric";
  return date.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric", year });
}

/** Redone every time, because "Today" doesn't stay that way. */
function nameDays(): void {
  for (const group of list.children) {
    const name = dayName((group as HTMLElement).dataset.day!);
    const heading = group.firstElementChild!;
    if (heading.textContent !== name) heading.textContent = name;
  }
}

/** Takes the newest matches, newest first. */
export function showMatches(latest: Match[]): void {
  for (const m of latest.toReversed()) {
    if (m.id > newest) add(m, "prepend");
    else rows.get(m.id)?.draw(m);
  }
  nameDays();
  $("columns").hidden = rows.size === 0;
  $("no-matches").hidden = rows.size > 0;
}

let loading = false;

/** True until there's a screen or so of matches past what's in view. */
const needsMore = () =>
  rows.size > 0 && !$("matches-panel").hidden && scroller.scrollHeight - scroller.scrollTop < scroller.clientHeight + 600;

async function loadOlder(): Promise<void> {
  if (loading) return;
  loading = true;
  try {
    while (needsMore()) {
      const older = await olderMatches(oldest);
      if (older.length === 0) break;
      for (const m of older) add(m, "append");
      nameDays();
    }
  } finally {
    loading = false;
  }
}

scroller.addEventListener("scroll", () => void loadOlder(), { passive: true });
new ResizeObserver(() => void loadOlder()).observe(scroller);
