import { AGENT_NAME } from "../api";
import { count } from "../components";
import { kindName } from "../memories/words";
import { GROUPS, type Dot, type Group } from "./dots";

const COUNTED: Record<Group, [string, string]> = {
  note: ["note", "notes"],
  session: ["past session", "past sessions"],
  tag: ["tag", "tags"],
  entity: ["name", "names"],
  memory: ["memory", "memories"],
  project: ["project", "projects"],
};

const KIND: Record<string, string> = {
  markdown: "Note", pdf: "Note, from a PDF", web: "Note, from a web page",
  transcript: "Past session", tag: "Tag", entity: "Name", memory: "Memory", project: "Project",
};

export const PLAIN_NOTE = KIND.markdown;

export const howMany = (dots: Dot[], group: Group): number => dots.filter((dot) => dot.group === group).length;

export const counted = (n: number, group: Group): string => count(n, ...COUNTED[group]);

const knownKind = (dot: Dot): string | undefined => (dot.entity_kind === "name" ? undefined : dot.entity_kind);

export function kindOf(dot: Dot): string {
  const more = dot.memory_kind ? kindName(dot.memory_kind) : knownKind(dot);
  const kind = KIND[dot.kind] ?? dot.kind;
  return more ? `${kind}, ${more.toLowerCase()}` : kind;
}

export const agentName = (agent: string): string => AGENT_NAME[agent] ?? agent;

export const agentsOf = (dots: Dot[]): string[] => [...new Set(dots.flatMap((dot) => (dot.agent ? [agentName(dot.agent)] : [])))].sort();

export const nameInDrawing = (dot: Dot): string => (knownKind(dot) ? `${dot.title} (${knownKind(dot)})` : dot.title);

export function describeDrawing(dots: Dot[], notShown: string | null): string {
  if (dots.length === 0) return ["A drawing without dots.", notShown].filter(Boolean).join(" ");
  const kinds = GROUPS.map((group) => ({ group, n: howMany(dots, group) })).filter(({ n }) => n > 0);
  const all = new Intl.ListFormat("en-GB").format(kinds.map(({ group, n }) => counted(n, group)));
  return `A drawing of ${all}. To choose a dot by its name, use the field “Find a dot”.`;
}
