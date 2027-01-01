import { format } from "./backend";

/** The default, which only mutators change. The API hides when an opponent is back, so waits can't be timed. */
const RESPAWN_SECONDS = 3;

const amount = (n: number, unit: string) => (n > 0 ? [`${format(n)} ${unit}${n === 1 ? "" : "s"}`] : []);

/** In the two biggest units, rounded, because a goal can cut a wait short. */
function duration(seconds: number): string {
  const minutes = Math.round(seconds / 60);
  const hours = Math.round(seconds / 3600);
  let parts;
  if (seconds < 60) parts = amount(seconds, "second");
  else if (minutes < 24 * 60) parts = [...amount(Math.floor(minutes / 60), "hour"), ...amount(minutes % 60, "minute")];
  else parts = [...amount(Math.floor(hours / 24), "day"), ...amount(hours % 24, "hour")];
  return parts.join(" and ");
}

export function respawnWait(demos: number): string {
  return demos > 0 ? `Opponents have waited about ${duration(demos * RESPAWN_SECONDS)} to respawn.` : "";
}
