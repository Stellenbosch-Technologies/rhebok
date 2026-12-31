const BRITISH = "en-GB";

const at = (unix: number) => new Date(unix * 1000);

export const day = (unix: number): string => at(unix).toLocaleDateString(BRITISH, { day: "numeric", month: "long", year: "numeric" });

export const moment = (unix: number): string => `${day(unix)}, ${at(unix).toLocaleTimeString(BRITISH, { hour: "2-digit", minute: "2-digit" })}`;
