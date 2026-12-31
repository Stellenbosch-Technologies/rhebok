import type { Stats } from "../api";
import { AGENT_NAME } from "../api";
import { count, Part } from "../components";
import type { IndexRunner } from "../indexRun";
import { Press } from "../Press";
import { NewsOfTheRun, readsScans, RunProgress } from "../RunStatus";
import { notesAndSessions } from "../search/answer";

type Slice = { key: string; words: string; count: number };

const SOURCE: Record<string, [string, string?]> = {
  markdown: ["Markdown file"],
  pdf: ["PDF"],
  web: ["web page"],
  memory: ["memory", "memories"],
};

const sessionsOf = (agent: string | undefined, n: number): Slice => ({
  key: `transcript:${agent ?? ""}`,
  words: `${count(n, "session")}${agent ? ` with ${AGENT_NAME[agent] ?? agent}` : ""}`,
  count: n,
});

function slicesOf(stats: Stats): Slice[] {
  const agents = Object.entries(stats.sessions_by_agent ?? {}).filter(([, n]) => n > 0);
  const slices = Object.entries(stats.by_source).filter(([, n]) => n > 0).flatMap(([source, n]) => {
    if (source === "transcript" && agents.length > 1) return agents.map(([agent, sessions]) => sessionsOf(agent, sessions));
    if (source === "transcript") return [sessionsOf(agents[0]?.[0], n)];
    return [{ key: source, words: SOURCE[source] ? count(n, ...SOURCE[source]) : `${n} from ${source}`, count: n }];
  });
  return slices.sort((a, b) => b.count - a.count);
}

const shade = (rank: number) => ({ background: `color-mix(in srgb, var(--base-accent) ${Math.max(20, 100 - rank * 21)}%, var(--base-canvas))` });

function WhereFrom({ slices }: { slices: Slice[] }) {
  if (slices.length === 0) return null;
  if (slices.length === 1) return <p>{slices[0].count === 1 ? "It comes" : "They come"} from {slices[0].words}.</p>;
  return (
    <div className="health-from">
      <div className="health-bar" aria-hidden="true">
        {slices.map((slice, i) => <span key={slice.key} style={{ flexGrow: slice.count, ...shade(i) }} />)}
      </div>
      <ul className="base-tabular" aria-label="What they come from">
        {slices.map((slice, i) => <li key={slice.key}><i aria-hidden="true" style={shade(i)} />{slice.words}</li>)}
      </ul>
    </div>
  );
}

function ScannedPdfs({ runner: { progress, isBusy }, waiting }: { runner: IndexRunner; waiting: number }) {
  const isReading = readsScans(progress);
  if (!isReading && waiting === 0) return null;
  return (
    <div data-testid="ocr-queue">
      <h3 className="field-name">Scanned PDFs</h3>
      {isReading
        ? <RunProgress progress={progress} />
        : <p>{count(waiting, "scanned PDF")} {waiting === 1 ? "waits" : "wait"} for text recognition (OCR).{!isBusy && ` The next index run reads ${waiting === 1 ? "it" : "them"}.`}</p>}
    </div>
  );
}

function WhatThereIs({ stats }: { stats: Stats }) {
  const { documents, chunks, model } = stats;
  if (documents === 0) return <p data-testid="documents">Nothing is indexed yet.</p>;
  const them = documents === 1 ? "it" : "them";
  return (
    <>
      <p className="health-count" data-testid="documents">
        <b>{notesAndSessions(stats)}</b> with {count(chunks, "passage")}{documents > 1 && `, about ${Math.round(chunks / documents)} each`}
      </p>
      <WhereFrom slices={slicesOf(stats)} />
      <p className="base-note base-quiet">{model ? <>The model that reads {them} is <code title={model}>{model.split("@")[0]}</code>.</> : `No model has read ${them} yet.`}</p>
    </>
  );
}

export function Indexed({ stats, runner }: { stats: Stats; runner: IndexRunner }) {
  const { state, progress, isBusy } = runner;
  return (
    <Part
      title="What is indexed"
      testid="index-panel"
      aside={<Press isOff={isBusy} onPress={() => runner.start(false)}>{state.phase === "starting" ? "Starting…" : isBusy ? "Indexing…" : "Index now"}</Press>}
    >
      {state.phase === "running" && !readsScans(progress) && <RunProgress progress={progress} isWhole={state.reindex} />}
      <div role="status"><NewsOfTheRun runner={runner} /></div>
      <WhatThereIs stats={stats} />
      <ScannedPdfs runner={runner} waiting={stats.ocr_pending?.length ?? 0} />
    </Part>
  );
}
