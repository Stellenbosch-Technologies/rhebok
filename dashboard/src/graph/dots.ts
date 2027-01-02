import { MEMORY_SHADE, PALETTE, type Graph, type GraphEdge } from "../api";

export type Group = "note" | "session" | "tag" | "entity" | "memory" | "project";

export type Dot = {
  id: string;
  title: string;
  label: string;
  kind: string;
  group: Group;
  color: string;
  inbound: number;
  lines: number;
  agent?: string;
  memory_id?: string;
  memory_kind?: string;
  entity_kind?: string;
  x?: number;
  y?: number;
};

export type Dots = Map<string, Dot>;

export const GROUPS: Group[] = ["note", "session", "tag", "entity", "memory", "project"];

const GROUP_OF: Record<string, Group> = { transcript: "session", tag: "tag", entity: "entity", memory: "memory", project: "project" };

type Named = Omit<Dot, "label" | "group" | "color" | "lines">;

const groupOf = (kind: string): Group => GROUP_OF[kind] ?? "note";

const colorOf = (dot: Named): string => MEMORY_SHADE[dot.memory_kind ?? ""] ?? PALETTE[groupOf(dot.kind)];

export const ends = (edge: GraphEdge): [string, string] => [edge.from, edge.kind === "tagged" ? `tag:${edge.to}` : edge.to];

function linesPerDot(edges: GraphEdge[]): Map<string, number> {
  const lines = new Map<string, number>();
  for (const id of edges.flatMap(ends)) lines.set(id, (lines.get(id) ?? 0) + 1);
  return lines;
}

function labels(dots: Named[]): Map<string, string> {
  const same = new Map<string, Named[]>();
  for (const dot of dots) {
    const key = `${groupOf(dot.kind)} ${dot.title}`;
    same.set(key, [...(same.get(key) ?? []), dot]);
  }
  return new Map([...same.values()].flatMap((all) => all.map((dot, i) => [dot.id, all.length > 1 ? `${dot.title}, ${i + 1} of ${all.length}` : dot.title] as const)));
}

export function dotsOf(graph: Graph): Dots {
  const named: Named[] = [
    ...graph.nodes.map(({ id, title, source_type, inbound, agent, memory_id, memory_kind }) => ({ id, title, kind: source_type, inbound, agent, memory_id, memory_kind })),
    ...graph.entities.map((e) => ({ id: e.id, title: e.name, entity_kind: e.kind, kind: "entity", inbound: 0 })),
    ...graph.tags.map((t) => ({ id: `tag:${t}`, title: `#${t}`, kind: "tag", inbound: 0 })),
  ];
  const label = labels(named);
  const lines = linesPerDot(graph.edges);
  return new Map(named.map((dot) => [dot.id, { ...dot, label: label.get(dot.id)!, group: groupOf(dot.kind), color: colorOf(dot), lines: lines.get(dot.id) ?? 0 }]));
}

export function linesBetween(graph: Graph, dots: Dot[]) {
  const drawn = new Set(dots.map((dot) => dot.id));
  return graph.edges
    .map((edge) => ({ edge, ends: ends(edge) }))
    .filter(({ ends: [from, to] }) => drawn.has(from) && drawn.has(to))
    .map(({ edge, ends: [source, target] }) => ({ source, target, kind: edge.kind }));
}
