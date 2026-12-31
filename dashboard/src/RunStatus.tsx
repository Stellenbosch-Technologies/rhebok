import type { ReactNode } from "react";
import type { Progress } from "./api";
import { count, Meter, written } from "./components";
import type { IndexRunner, IndexState } from "./indexRun";
import { Notice } from "./Notice";
import { WithCode } from "./WithCode";

function timeLeft({ eta_s }: Progress): string {
  return eta_s === undefined ? "" : `, about ${count(Math.max(1, Math.round(eta_s / 60)), "minute")} left`;
}

export const readsScans = ({ phase }: Progress): boolean => phase === "ocr_recognize" || phase === "ocr_index";

function howFar(progress: Progress): string {
  if (progress.idle) return "Preparing…";
  const { docs_done: done = 0, docs_total: total = 0, pct = 0, phase } = progress;
  if (phase === "ocr_recognize" && done === 0) return `rhebok starts to read ${count(total, "scanned PDF")}`;
  if (phase === "ocr_recognize") return `${written(done)} of ${count(total, "scanned PDF")} read${timeLeft(progress)}`;
  if (phase === "ocr_index") return `${written(done)} of ${count(total, "scanned PDF")} indexed${timeLeft(progress)}`;
  return `${Math.round(pct)}%, ${written(done)} of ${count(total, "file")}${timeLeft(progress)}`;
}

export function RunProgress({ progress, isWhole = false }: { progress: Progress; isWhole?: boolean }) {
  return (
    <div data-testid={readsScans(progress) ? "ocr-progress" : "index-progress"}>
      <Meter percent={progress.idle ? 0 : (progress.pct ?? 0)} label={isWhole ? "The full re-index" : "The index run"}>{howFar(progress)}</Meter>
    </div>
  );
}

export function RunIsSilent() {
  return (
    <Notice kind="review" title="rhebok does not answer">
      <p>The index run can still be going on. This page asks again all the time. If it takes long, look whether rhebok still runs.</p>
    </Notice>
  );
}

export function RunFailed({ state, children }: { state: Extract<IndexState, { phase: "failed" }>; children?: ReactNode }) {
  return (
    <Notice kind="blocked" title={state.pid === undefined ? "The index run did not start" : "The index is not up to date"}>
      <p className="index-reason"><WithCode>{state.reason}</WithCode></p>
      {children}
    </Notice>
  );
}

export function NewsOfTheRun({ runner: { state, isSilent } }: { runner: IndexRunner }) {
  if (state.phase === "starting") return <p className="base-quiet">{state.reindex ? "The full re-index starts…" : "The index run starts…"}</p>;
  if (state.phase === "running" && isSilent) return <RunIsSilent />;
  if (state.phase === "done") return <Notice title={state.reindex ? "Full re-index finished" : "Index finished"}><p>The numbers and the graph are up to date.</p></Notice>;
  if (state.phase === "failed") return <RunFailed state={state} />;
  return null;
}

export function IndexStatus({ runner }: { runner: IndexRunner }) {
  const { state } = runner;
  return (
    <div>
      {state.phase === "running" && <RunProgress progress={state.progress} isWhole={state.reindex} />}
      <div role="status"><NewsOfTheRun runner={runner} /></div>
    </div>
  );
}
