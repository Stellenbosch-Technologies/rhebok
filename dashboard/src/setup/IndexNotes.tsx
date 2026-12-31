import { useEffect, useRef, useState } from "react";
import type { IndexPhase } from "../api";
import { useIndexRunner, type IndexState } from "../indexRun";
import { Notice } from "../Notice";
import { RunFailed, RunIsSilent, RunProgress } from "../RunStatus";
import { firstQuestion } from "./firstQuestion";

const DOES: Record<IndexPhase, string> = {
  index: "rhebok indexes your notes.",
  ocr_recognize: "rhebok reads the words in scanned PDFs.",
  ocr_index: "rhebok indexes the words from scanned PDFs.",
};

function whatHappens(state: IndexState, isWaiting: boolean): string {
  if (isWaiting) return "Another index run is going on. When it ends, rhebok reads your folders.";
  if (state.phase === "starting") return "The indexing starts…";
  if (state.phase === "running") return state.progress.idle ? "rhebok gets ready…" : DOES[state.progress.phase ?? "index"];
  return state.phase === "done" || state.phase === "ended" ? "The index is ready. rhebok now picks a first question from your notes…" : "";
}

type Props = { onDone: (query: string) => void; onRestarted: () => void; onPickFolders: () => void };

export function IndexNotes({ onDone, onRestarted, onPickFolders }: Props) {
  const runner = useIndexRunner();
  const { state, isBusy, isSilent } = runner;
  const [hasNothing, setHasNothing] = useState(false);
  const [isWaiting, setIsWaiting] = useState(isBusy);
  const lastPhase = useRef<IndexState["phase"] | null>(null);
  const isHere = useRef(true);
  useEffect(() => {
    isHere.current = true;
    return () => {
      isHere.current = false;
    };
  }, []);
  useEffect(() => {
    const before = lastPhase.current;
    lastPhase.current = state.phase;
    if (state.phase === "running" && before !== "starting") setIsWaiting(true);
    if (isBusy) return;
    if (before === null || isWaiting) {
      setIsWaiting(false);
      runner.start(false);
      return;
    }
    if (state.phase !== "done" && state.phase !== "ended") return;
    firstQuestion().then((question) => {
      if (!isHere.current) return;
      if (question === null) setHasNothing(true);
      else onDone(question);
    });
  }, [state.phase]);
  const tryAgain = () => {
    onRestarted();
    runner.start(false);
  };
  if (hasNothing) {
    return (
      <div role="alert">
        <Notice kind="review" title="rhebok found no notes">
          <p>The index run is finished, but there was nothing to read. Pick a folder that holds your notes.</p>
          <button type="button" className="base-button base-button-main" onClick={onPickFolders}>Pick a folder</button>
        </Notice>
      </div>
    );
  }
  return (
    <div className="fields">
      <p>rhebok reads every file, cuts it into passages and gives each passage to the embedding model, so that a question finds it by its meaning. Later runs read only new and changed files.</p>
      <div>
        <p className="field-name" role="status">{whatHappens(state, isWaiting)}</p>
        {state.phase === "running" && <RunProgress progress={state.progress} />}
        <div role="alert">
          {state.phase === "running" && isSilent && <RunIsSilent />}
          {state.phase === "failed" && (
            <RunFailed state={state}>
              <button type="button" className="base-button base-button-main" onClick={tryAgain}>Try again</button>
            </RunFailed>
          )}
        </div>
      </div>
    </div>
  );
}
