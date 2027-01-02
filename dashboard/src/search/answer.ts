import type { Agent, Explain, HitSummary, Stats } from "../api";

export type LeftOut = { name: string; hits: HitSummary[]; sentence: string };

export const TIERS = ["instant", "fast", "balanced", "thorough", "exhaustive"];
const FIRST_TIER_WITH_LINKS = 2;

export const tierOfAgent = (stats: Stats | null): number | undefined =>
  stats?.tiers && Math.min(stats.tiers.hook, TIERS.length - 1);

export type Takes = "notes" | "nothing yet" | "needs repair" | "nothing by itself" | "switched off" | "nothing as set";

export type Answer = { ex: Explain; question: string; tier?: number };

export type YourAgent = { takes: Takes | null; tier?: number; hasProjects: boolean };

const GETS_NOTHING_WITH: Record<string, string[]> = { off: ["claude-code", "hermes"], command: ["hermes"] };

const isConnected = (agent: Agent) => agent.status.state === "connected";
const needsRepair = (agent: Agent) => agent.status.state === "stale" || agent.status.state === "broken";

export function whatAgentsTake(agents: Agent[], injector: string | undefined): Takes {
  const withHook = agents.filter((a) => a.capabilities.prompt_hook);
  const connected = withHook.filter(isConnected);
  if (connected.length > 0) {
    const getsNothing = GETS_NOTHING_WITH[injector ?? ""] ?? [];
    if (connected.some((a) => !getsNothing.includes(a.id))) return "notes";
    return injector === "off" ? "switched off" : "nothing as set";
  }
  if (withHook.some(needsRepair)) return "needs repair";
  if (agents.some(isConnected)) return "nothing by itself";
  return agents.some(needsRepair) ? "needs repair" : "nothing yet";
}

const WAYS = [["vector", "meaning"], ["bm25", "word"], ["entities", "name"], ["graph", "link"]] as const;

const ORIGIN: Record<string, string> = {
  lesson: "A saved lesson.",
  fact: "A saved fact.",
  episode: "A memory of a past session.",
  transcript: "From a past session.",
  pdf: "From a PDF.",
  web: "From a web page.",
};

const PREVIEW_LENGTH = 180;
const EXCERPT_LENGTH = 1200;

export const stageHits = (ex: Explain, stage: string): HitSummary[] => ex.stages.find((s) => s.name === stage)?.hits ?? [];

export const boostOf = (ex: Explain, hit: HitSummary) => ex.boosts?.find((b) => b.chunk_id === hit.chunk_id);

export const part = (hit: HitSummary): string => hit.heading.split(" > ").join(" › ");

const withoutNoise = (threshold: number): number => Number(threshold.toPrecision(7));

export const gate = (threshold: number): string => String(withoutNoise(threshold));

export function whyEmpty(ex: Explain, stage: string, tier: number | undefined): string {
  if (stage === "vector" && ex.vectors_unavailable) return "This part of the index is still empty.";
  if (ex.stages.some((s) => s.name === stage)) return "It found nothing.";
  const quality = tier === undefined ? "This quality" : `The quality “${TIERS[tier]}”`;
  if (stage === "graph" && tier !== undefined && tier < FIRST_TIER_WITH_LINKS) return `${quality} does not use links.`;
  return ex.degraded ? "There was no time for it." : `${quality} does not use it.`;
}

export function relevance(hit: HitSummary, threshold: number): string {
  const short = hit.relevance.toFixed(3);
  const staysOnItsSide = Number(short) >= withoutNoise(threshold) === hit.relevance >= threshold;
  return staysOnItsSide ? short : hit.relevance.toFixed(6);
}

const unscored = (ex: Explain, hit: HitSummary) => Boolean(ex.vectors_unavailable) && hit.relevance === 0;

export const score = (ex: Explain, hit: HitSummary): string => (unscored(ex, hit) ? "No score yet" : `Relevance ${relevance(hit, ex.threshold)}`);

function listed(parts: string[]): string {
  return parts.length < 2 ? (parts[0] ?? "") : `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}`;
}

export function sentHits(ex: Explain): HitSummary[] {
  const sent = new Set(ex.injected);
  return ex.fused.filter((h) => sent.has(h.chunk_id));
}

const documents = (hits: HitSummary[]) => new Set(hits.map((h) => h.doc_id));

const counted = (count: number, one: string, many = `${one}s`) => `${count.toLocaleString("en")} ${count === 1 ? one : many}`;

export const goes = ({ ex, tier }: Answer, agent: YourAgent): boolean =>
  agent.takes === "notes" && !ex.words_needed && (tier === undefined || tier === agent.tier);

export function headline(answer: Answer, agent: YourAgent): string {
  const sent = sentHits(answer.ex);
  const notes = documents(sent).size;
  const what = sent.length === 0 ? "Nothing" : sent.length > notes ? `${counted(sent.length, "passage")} from ${counted(notes, "note")}` : counted(notes, "note");
  const isOne = sent.length < 2;
  if (answer.ex.words_needed) return `${what} ${isOne ? "fits" : "fit"} what you typed`;
  if (!goes(answer, agent)) return `${what} would go to your agent`;
  return `${what} ${isOne ? "goes" : "go"} to your agent`;
}

const WHY_NOT: Record<Exclude<Takes, "notes">, string> = {
  "nothing yet": "No agent is connected yet. You can connect one in Integrations.",
  "needs repair": "The connection to your agent needs repair, so notes may not reach it. You can repair it in Integrations.",
  "nothing by itself": "Your agent asks rhebok by itself when it needs notes, so rhebok adds nothing to its prompts.",
  "switched off": "Adding notes to prompts is switched off. You can change it in Settings, under Retrieval.",
  "nothing as set": "Your agent gets no notes with “Who adds context” as it is set. You can change it in Settings, under Retrieval.",
};

export function condition({ ex, tier }: Answer, agent: YourAgent): string | null {
  if (agent.takes && agent.takes !== "notes") return WHY_NOT[agent.takes];
  if (ex.words_needed) return `Your agent gets notes only with a prompt of ${ex.words_needed} words or more. Ask a longer question to see what it gets.`;
  if (tier !== undefined && agent.tier !== undefined && tier !== agent.tier) return `Your agent searches at the quality “${TIERS[agent.tier]}”, so it can get other notes.`;
  return agent.hasProjects ? "In the folder of a project, your agent gets only the notes of that project, and the memories that apply there." : null;
}

export const notesAndSessions = ({ documents, by_source }: Pick<Stats, "documents" | "by_source">): string => {
  const sessions = by_source.transcript ?? 0;
  const notes = documents - sessions;
  return listed([...(notes > 0 || sessions === 0 ? [counted(notes, "note")] : []), ...(sessions > 0 ? [counted(sessions, "past session")] : [])]);
};

export const contents = (stats: Stats, memories: number): string =>
  `${notesAndSessions(stats)} with ${counted(stats.chunks, "passage")}${memories > 0 ? `, and ${counted(memories, "saved memory", "saved memories")}` : ""}`;

function duration(ms: number): string {
  return ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`;
}

export function found(ex: Explain): string {
  const ways = WAYS.flatMap(([stage, way]) => {
    const count = stageHits(ex, stage).length;
    return count > 0 ? [{ count, way }] : [];
  });
  if (ways.length === 0) return `Nothing was found, in ${duration(ex.elapsed_ms)}.`;
  const parts = ways.map(({ count, way }, i) => (i === 0 ? `${counted(count, "passage")} found by ${way}` : `${count} by ${way}`));
  return `${listed(parts)}, in ${duration(ex.elapsed_ms)}.`;
}

export function forFolder(hit: HitSummary): string | undefined {
  const folder = hit.memory_project?.split("/").filter(Boolean).pop();
  return folder && `for the folder “${folder}”`;
}

export function origin(hit: HitSummary): string | undefined {
  const words = ORIGIN[hit.memory_kind ?? hit.source_type];
  const folder = forFolder(hit);
  return words && folder ? `${words.slice(0, -1)}, ${folder}.` : words;
}

export function reasons(ex: Explain, hit: HitSummary): string[] {
  const ways = WAYS.filter(([stage]) => stageHits(ex, stage).some((h) => h.chunk_id === hit.chunk_id)).map(([, way]) => `by ${way}`);
  const from = origin(hit);
  return [
    `Found ${listed(ways)}.`,
    ...(boostOf(ex, hit) ? ["Rare words in your question lifted it."] : []),
    ...(from ? [from] : []),
    ...(hit.superseded_by ? [`“${hit.superseded_by}” replaced it.`] : hit.superseded ? ["Its status says that it was replaced."] : []),
    ...(ex.cut === hit.chunk_id ? ["Only its first part fits in the prompt."] : []),
  ];
}

function several(hits: HitSummary[], sent: HitSummary[]): string {
  const elsewhere = documents(sent);
  const eachFromAnotherNote = documents(hits).size === hits.length && !hits.some((h) => elsewhere.has(h.doc_id));
  const noun = eachFromAnotherNote ? "note" : "passage";
  return `${hits.length} ${sent.length > 0 ? "more " : ""}${noun}${hits.length === 1 ? "" : "s"}`;
}

const LIMIT = "limit of text for one prompt";

export function leftOut(ex: Explain): LeftOut[] {
  const sent = sentHits(ex);
  const chosen = new Set(ex.fused.map((h) => h.chunk_id));
  const sentIds = new Set(ex.injected);
  const pool = stageHits(ex, "fused");
  const noRoom = ex.fused.filter((h) => !sentIds.has(h.chunk_id));
  const beyond = pool.filter((h) => h.relevance >= ex.threshold && !chosen.has(h.chunk_id));
  const low = pool.filter((h) => h.relevance < ex.threshold);
  const under = low.filter((h) => !unscored(ex, h));
  const noScore = low.filter((h) => unscored(ex, h));
  const groups: LeftOut[] = [
    { name: "no-room", hits: noRoom, sentence: `${several(noRoom, sent)} scored high enough, but rhebok reached its ${LIMIT}. You can change it in Settings, under Retrieval: “Max tokens” of the prompt hook.` },
    { name: "beyond", hits: beyond, sentence: `${several(beyond, sent)} scored high enough, but rhebok takes ${ex.fused.length} at most.` },
    { name: "under", hits: under, sentence: `${several(under, sent)} scored under ${gate(ex.threshold)}, ${leavesOut(under)}` },
    { name: "no-score", hits: noScore, sentence: `${several(noScore, sent)} ${noScore.length === 1 ? "has" : "have"} no score yet, ${leavesOut(noScore)}` },
  ];
  return groups.filter((g) => g.hits.length > 0);
}

const leavesOut = (hits: HitSummary[]) => `so rhebok leaves ${hits.length === 1 ? "it" : "them"} out.`;

export function whyNothing(ex: Explain): string {
  const pool = stageHits(ex, "fused");
  if (pool.length === 0) return "No note matches this question.";
  const scored = pool.filter((h) => !unscored(ex, h));
  if (scored.length === 0) return pool.length === 1 ? "It has no score yet." : "None of them has a score yet.";
  const best = scored.reduce((a, b) => (b.relevance > a.relevance ? b : a));
  if (best.relevance >= ex.threshold) return `The best match is longer than rhebok's ${LIMIT}.`;
  const others = scored.length < pool.length ? " Some of them have no score yet." : "";
  return `The best match scored ${relevance(best, ex.threshold)}, and a note needs ${gate(ex.threshold)} or more.${others}`;
}

const withoutMarks = (line: string) =>
  line
    .replace(/^\s*\|(.+)\|\s*$/, (_, cells: string) => cells.trim().replace(/\s*\|\s*/g, ", "))
    .replace(/^\s*(?:#+|[-*+]|\d+\.|>)\s+/, "")
    .replace(/\[\[(?:[^\]|]*\|)?([^\]]*)\]\]/g, "$1")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/(\*\*|__|\*|`)(?=\S)(.+?)(?<=\S)\1/g, "$2")
    .replace(/\s+/g, " ")
    .trim();

const hasWords = (line: string) => /[\p{L}\p{N}]/u.test(line);

const isHeading = (line: string) => /^\s*#{1,6}\s/.test(line);

const isEdgeOfCode = (line: string) => /^\s*(?:`{3,}[^`]*|~{3,}.*)$/.test(line);

const isBlankOrRule = (line: string) => /^[\s=*_-]*$/.test(line);

export function passage(hit: HitSummary): string {
  const titles = new Set([hit.title, ...hit.heading.split(" > ")].map((t) => withoutMarks(t).toLowerCase()));
  const lines = hit.excerpt.split("\n");
  const start = lines.findIndex((line) => !isBlankOrRule(line) && !titles.has(withoutMarks(line).toLowerCase()));
  return start < 0 ? hit.excerpt.trim() : lines.slice(start).join("\n").trimEnd();
}

function wordsAndHeadings(text: string): { line: string; opensSection: boolean }[] {
  let inCode = false;
  return text.split("\n").flatMap((line) => {
    if (isEdgeOfCode(line)) inCode = !inCode;
    return isEdgeOfCode(line) || !hasWords(line) ? [] : [{ line, opensSection: !inCode && isHeading(line) }];
  });
}

export const goesOn = (hit: HitSummary): string | null =>
  [...hit.excerpt].length > EXCERPT_LENGTH ? `The passage goes on: this page shows its first ${EXCERPT_LENGTH.toLocaleString("en")} characters.` : null;

export function preview(hit: HitSummary): string {
  const lines = wordsAndHeadings(passage(hit));
  const start = lines.findIndex(({ opensSection }) => !opensSection);
  const next = lines.findIndex(({ opensSection }, i) => i > start && opensSection);
  const words = lines.slice(Math.max(start, 0), next < 0 ? undefined : next).map(({ line }) => withoutMarks(line)).join(" ");
  if (words.length <= PREVIEW_LENGTH) return words;
  const cut = words.slice(0, PREVIEW_LENGTH);
  return `${cut.slice(0, Math.max(cut.lastIndexOf(" "), PREVIEW_LENGTH / 2)).replace(/[\s,;:.]+$/, "")}…`;
}
