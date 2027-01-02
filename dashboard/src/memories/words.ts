import type { Memory } from "../api";

export const KINDS = ["lesson", "fact", "episode"] as const;

const NAME: Record<string, string> = { lesson: "Lesson", fact: "Fact", episode: "Past session" };

export const FILTER_NAME: Record<string, string> = { all: "All", lesson: "Lessons", fact: "Facts", episode: "Past sessions" };

export const MEANS: Record<string, string> = { lesson: "a rule to follow", fact: "something that stays true", episode: "what was done, and why" };

export const SAVED_BY: Record<string, string> = { user: "You", claude: "Your agent", distill: "rhebok, from a past session" };

export const kindName = (kind: string): string => NAME[kind] ?? kind;

export const projectOf = (memory: Memory): string => memory.facts.project ?? "";

const projectName = (memory: Memory): string => memory.project_name ?? memory.facts.project ?? "";

export function namesOfProjects(memories: Memory[]): Map<string, string> {
  const projects = [...new Map(memories.map((memory) => [projectOf(memory), projectName(memory)]))];
  const isShared = (name: string) => projects.filter(([, other]) => other === name).length > 1;
  return new Map(projects.map(([path, name]) => [path, isShared(name) ? `${name} (${path})` : name]));
}

export const appliesTo = (memory: Memory, names: Map<string, string>): string =>
  memory.facts.project == null ? "for every project" : `for ${names.get(projectOf(memory))}`;

export const hasOwnTitle = ({ title, text }: Memory): boolean => !text.trim().startsWith(title.replace(/…$/, ""));

export const WAS_GONE = "This memory was gone already";

export const isGone = (reason: string): boolean => reason.startsWith("no memory with id");

export function firstLine(text: string): string {
  const line = text.split("\n").find((l) => l.trim() !== "");
  return (line ?? text).trim();
}

export function clip(text: string, max = 60): string {
  const line = firstLine(text);
  return line.length > max ? `${line.slice(0, max).trimEnd()}…` : line;
}
