import { getCurrentWindow } from "@tauri-apps/api/window";
import { format, run, watch } from "./state";

const $ = (id: string) => document.getElementById(id)!;
const counter = $("counter");
const toolbar = $("toolbar");
let shown: number | null = null;

void watch((s) => {
  $("number").textContent = format(s.total);
  counter.style.setProperty("--opacity", String(s.settings.opacity));
  counter.classList.toggle("hidden", !s.visible);
  // Flash for demos, not for corrections typed into settings.
  if (shown !== null && s.total > shown && s.inMatch) {
    counter.classList.remove("bump");
    void counter.offsetWidth;
    counter.classList.add("bump");
  }
  shown = s.total;
  document.body.classList.toggle("moving", s.moving !== null);
  toolbar.hidden = s.moving === null;
  toolbar.classList.toggle("below", s.toolbarBelow);
});

counter.addEventListener("animationend", (e) => {
  if (e.target === counter) counter.classList.remove("bump");
});
document.body.addEventListener("mousedown", (e) => {
  if (document.body.classList.contains("moving") && !(e.target as Element).closest("button")) {
    void getCurrentWindow().startDragging();
  }
});
$("done").addEventListener("click", () => void run("finish_move", { reset: false }));
$("reset").addEventListener("click", () => void run("finish_move", { reset: true }));
