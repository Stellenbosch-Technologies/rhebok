import { getGraph } from "../api";

const GENERIC_QUERY = "what did I work on recently";
const NOT_DOCUMENTS = new Set(["memory", "project"]);

export async function firstQuestion(): Promise<string | null> {
  try {
    const graph = await getGraph();
    const documents = graph.nodes.filter((n) => !NOT_DOCUMENTS.has(n.source_type));
    if (documents.length === 0) return null;
    const notes = documents.filter((n) => n.source_type !== "transcript" && n.title.trim() !== "");
    notes.sort((a, b) => b.chunks - a.chunks || a.title.localeCompare(b.title));
    const title = notes[0]?.title.trim();
    return title ? `what do my notes say about ${title}` : GENERIC_QUERY;
  } catch {
    return GENERIC_QUERY;
  }
}
