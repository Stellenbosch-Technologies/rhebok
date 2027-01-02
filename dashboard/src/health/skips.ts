import type { Skip, SkipKind } from "../api";

export const KINDS: Record<SkipKind, { title: string; explain: string }> = {
  unreadable: { title: "Could not be read", explain: "The computer refused to open these files. The error of each file says why." },
  failed: { title: "Could not be indexed", explain: "rhebok opened these files, but could not make notes of them. The reason of each file names the problem." },
  scanned: { title: "Scanned PDFs", explain: "These PDFs hold pictures of pages, not text. To read them, switch on text recognition (OCR) in Settings." },
  ocr_empty: { title: "No text found in the scans", explain: "Text recognition (OCR) ran on these PDFs and found no text. They can be blank, handwritten or too faint, or the recognition failed. The reason says which." },
  settling: { title: "Still being written", explain: "A session still adds to these files. The first index run after ten quiet minutes reads them." },
  empty: { title: "Empty sessions", explain: "These files of sessions hold no messages, so there is nothing to index. You lose nothing when you ignore them." },
};

const ORDER: SkipKind[] = ["unreadable", "failed", "scanned", "ocr_empty", "settling", "empty"];

type Suggestion = { label: string; pattern: string };

const baseName = (path: string): string => path.slice(path.lastIndexOf("/") + 1);

const parentOf = (path: string): string => path.slice(0, Math.max(1, path.lastIndexOf("/")));

const homeOf = (path: string): string | null => path.match(/^(\/Users\/[^/]+|\/home\/[^/]+)/)?.[1] ?? null;

function tilde(path: string): string {
  const home = homeOf(path);
  return home ? `~${path.slice(home.length)}` : path;
}

function commonFolder(paths: string[]): string {
  const split = paths.map((path) => parentOf(path).split("/"));
  const first = split[0] ?? [];
  let n = 0;
  while (n < first.length && split.every((parts) => parts[n] === first[n])) n++;
  return first.slice(0, n).join("/");
}

export function shortPath(path: string): { project: string | null; shown: string } {
  const home = homeOf(path);
  const rel = tilde(path);
  const session = rel.match(/^~\/\.claude\/projects\/([^/]+)\/(.*)$/);
  if (!session || !home) return { project: null, shown: rel };
  const encodedHome = home.replace(/\//g, "-");
  const dir = session[1].startsWith(encodedHome) ? session[1].slice(encodedHome.length + 1) : session[1];
  return { project: dir || "home", shown: session[2] };
}

export function errorOf({ io }: Skip): string | null {
  if (!io) return null;
  return io.os_error === null || io.os_error === undefined ? io.kind : `${io.kind}, system error ${io.os_error}`;
}

export function suggestionsFor(items: Skip[]): Suggestion[] {
  const out: Suggestion[] = [];
  if (items.length === 1) {
    out.push({ label: "This file", pattern: tilde(items[0].path) });
    out.push({ label: "Its folder", pattern: tilde(parentOf(items[0].path)) });
  }
  const names = new Map<string, number>();
  for (const { path } of items) names.set(baseName(path), (names.get(baseName(path)) ?? 0) + 1);
  const [name, times] = [...names.entries()].sort((a, b) => b[1] - a[1])[0] ?? ["", 0];
  if (name && (times > 1 || items.length === 1)) {
    const isOfWorkflows = items.some(({ path }) => path.includes("/subagents/workflows/") && baseName(path) === name);
    if (isOfWorkflows) out.push({ label: `Every ${name} of a workflow`, pattern: `subagents/workflows/*/${name}` });
    out.push({ label: `Every file with the name ${name}`, pattern: name });
  }
  if (items.length > 1) {
    const folder = commonFolder(items.map(({ path }) => path));
    if (folder && folder !== homeOf(folder) && folder.split("/").length > 3) out.push({ label: "The folder that they share", pattern: tilde(folder) });
  }
  return out;
}

export function groupsOf(skipped: Skip[], words: string): { kind: SkipKind; items: Skip[] }[] {
  const wanted = skipped.filter((s) => `${s.path} ${s.detail} ${s.io?.kind ?? ""}`.toLowerCase().includes(words));
  return ORDER.map((kind) => ({ kind, items: wanted.filter((s) => s.kind === kind) })).filter(({ items }) => items.length > 0);
}
