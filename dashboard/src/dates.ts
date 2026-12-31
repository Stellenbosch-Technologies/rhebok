const BRITISH = "en-GB";
const STEPS: [number, string][] = [[86400, "day"], [3600, "hour"], [60, "minute"]];

const at = (unix: number) => new Date(unix * 1000);

const day = (unix: number): string => at(unix).toLocaleDateString(BRITISH, { day: "numeric", month: "long", year: "numeric" });

export const shortDay = (unix: number): string => at(unix).toLocaleDateString(BRITISH, { day: "numeric", month: "short", year: "numeric" });

export const moment = (unix: number): string => `${day(unix)}, ${at(unix).toLocaleTimeString(BRITISH, { hour: "2-digit", minute: "2-digit" })}`;

export function ago(unix: number | null | undefined): string {
  if (!unix) return "never";
  const seconds = Math.max(0, Math.floor(Date.now() / 1000) - unix);
  const [size, name] = STEPS.find(([step]) => seconds >= step) ?? [];
  if (!size) return "just now";
  const count = Math.floor(seconds / size);
  return `${count} ${name}${count === 1 ? "" : "s"} ago`;
}
