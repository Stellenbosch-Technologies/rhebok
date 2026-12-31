import type { Graph } from "../api";
import { ends, type Dot, type Dots, type Group } from "./dots";
import { kindOf, PLAIN_NOTE } from "./words";

export type Linked = { id: string; dot?: Dot; how: string };
export type Links = { others: Linked[]; tags: Linked[]; names: Linked[] };

type Joined = { isTo: boolean; isFrom: boolean; kind: string };

const DOCUMENTS = new Set<Group>(["note", "session"]);

const NOT_INDEXED = "The past session it was saved from, which is not indexed";

export const HEADING: Record<Group, string> = {
  note: "Linked notes", session: "Linked notes", memory: "Belongs to",
  project: "Memories for this project", tag: "Notes with this tag", entity: "Notes with this name",
};

export const NOTHING: Record<Group, string> = {
  note: "No note is linked to this one.", session: "No note is linked to this one.", memory: "No project and no past session.",
  project: "No memory is saved for it.", tag: "No note has this tag.", entity: "No note has this name.",
};

function direction({ isTo, isFrom }: Joined): string {
  if (isTo && isFrom) return "They link to each other";
  return isTo ? "This note links to it" : "It links to this note";
}

function how(chosen: Dot, other: Dot | undefined, joined: Joined): string {
  if (!other) return joined.kind === "distilled-from" ? NOT_INDEXED : "Not in the graph";
  if (DOCUMENTS.has(chosen.group) && DOCUMENTS.has(other.group)) return direction(joined);
  const kind = kindOf(other);
  return kind === PLAIN_NOTE ? "" : kind;
}

// Every kind of edge counts, so a new KIND (a new frontmatter relation)
// appears automatically; a new edge TABLE would have to be added.
//
// One pair of documents can carry several edges — a prose wikilink AND a
// declared `superseded-by`, which is exactly what every ADR pair in a real
// vault looks like — and listing the same neighbour twice with nothing to
// tell the rows apart reads as a rendering bug.
function joinedTo(graph: Graph, id: string): Map<string, Joined> {
  const joined = new Map<string, Joined>();
  for (const edge of graph.edges) {
    const [from, to] = ends(edge);
    if (from !== id && to !== id) continue;
    const other = from === id ? to : from;
    const before = joined.get(other);
    joined.set(other, { isTo: from === id || before?.isTo === true, isFrom: to === id || before?.isFrom === true, kind: edge.kind });
  }
  return joined;
}

const byName = (a: Linked, b: Linked): number => (a.dot?.label ?? a.id).localeCompare(b.dot?.label ?? b.id, "en-GB", { numeric: true });

export function linksOf(graph: Graph, dots: Dots, chosen: Dot): Links {
  const all = [...joinedTo(graph, chosen.id)].map(([id, joined]) => ({ id, dot: dots.get(id), how: how(chosen, dots.get(id), joined) })).sort(byName);
  return {
    others: all.filter(({ dot }) => dot?.group !== "tag" && dot?.group !== "entity"),
    tags: all.filter(({ dot }) => dot?.group === "tag"),
    names: all.filter(({ dot }) => dot?.group === "entity"),
  };
}
