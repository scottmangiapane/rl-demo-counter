import { format, watch } from "./state";

const $ = (id: string) => document.getElementById(id)!;
const counter = $("counter");
let shown: number | null = null;

void watch((s) => {
  $("number").textContent = format(s.total);
  counter.style.setProperty("--opacity", String(s.settings.opacity));
  // Keep its side while fading out.
  if (s.visible) document.body.dataset.align = s.align;
  counter.classList.toggle("hidden", !s.visible);
  // Flash for demos, not for corrections typed into settings.
  if (shown !== null && s.total > shown && s.inMatch) {
    counter.classList.remove("bump");
    void counter.offsetWidth;
    counter.classList.add("bump");
  }
  shown = s.total;
});

counter.addEventListener("animationend", (e) => {
  if (e.target === counter) counter.classList.remove("bump");
});
