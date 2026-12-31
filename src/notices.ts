import { run, type State } from "./backend";
import { $, el } from "./dom";

/** Everything that needs the player's attention, most urgent first. */
function build(s: State): HTMLElement[] {
  const texts: string[] = [];
  if (s.saveError) texts.push(`Your count couldn't be saved: ${s.saveError}`);
  if (!s.connected) {
    if (s.configError) texts.push(`Couldn't turn on Rocket League's Stats API. ${s.configError}`);
    else if (s.configFound === false) texts.push("Rocket League wasn't found on this PC. Start it once, then reopen this app.");
    if (s.restartGame) texts.push("Restart Rocket League to start counting. Its Stats API was just turned on.");
    else if (s.gameRunning) texts.push("Rocket League is open but not connected yet. If this doesn't clear in a minute, restart the game.");
  }
  if (s.fullscreen) texts.push("The overlay is hidden because Rocket League is in Fullscreen. In the game, go to Settings > Video and set Display Mode to Borderless.");
  const notices = texts.map((text) => el("div", "notice", text));

  if (s.unidentified.length > 0) {
    const players = s.unidentified.map(({ id, name }) => {
      const button = el("button", "", name || id);
      button.onclick = () => void run("set_player", { id });
      return button;
    });
    const question = "Which player are you? Demos aren't being counted until you choose.";
    notices.unshift(el("div", "notice", question, el("div", "choices", ...players)));
  }
  return notices;
}

let drawn = "";

export function showNotices(state: State): void {
  const notices = build(state);
  // Left alone unless the words change, so a click is never lost.
  const html = notices.map((n) => n.outerHTML).join();
  if (html === drawn) return;
  drawn = html;
  $("notices").replaceChildren(...notices);
}
