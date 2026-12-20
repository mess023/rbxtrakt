import { splitTime } from "@/lib/player";

/**
 * `mm:ss.x` for a time in tenths of a second, the way the player prints
 * positions (`splitTime` pads the minutes). Integer maths on purpose: going
 * through fractional seconds would turn 5.8 s into `05.7`.
 */
export function formatDropTime(tenths: number): string {
  const t = Number.isFinite(tenths) ? Math.max(0, Math.round(tenths)) : 0;
  return `${splitTime(Math.floor(t / 10)).main}.${t % 10}`;
}

/**
 * Tenths of a second for `mm:ss.x`, or null when the text is not a time.
 * The tenths digit may be left out (`01:30` is 90 s); seconds stay below 60.
 */
export function parseDropTime(text: string): number | null {
  const match = /^(\d{1,4}):([0-5]?\d)(?:\.(\d))?$/.exec(text.trim());
  if (!match) return null;
  return (Number(match[1]) * 60 + Number(match[2])) * 10 + Number(match[3] ?? 0);
}
