import type { Explain } from "../api";
import { useIndexRunner } from "../indexRun";
import { Notice } from "../Notice";
import { IndexStatus } from "../RunStatus";

export function NothingIndexed({ onSetup }: { onSetup: () => void }) {
  const runner = useIndexRunner();
  if (runner.isBusy) {
    return (
      <Notice kind="review" title="rhebok reads your notes now">
        <p>It searches again when the index run is finished.</p>
        <IndexStatus runner={runner} />
      </Notice>
    );
  }
  return (
    <div role="alert">
      <Notice kind="review" title="Nothing is indexed yet">
        <p>rhebok has no notes to search. Choose your folders in the guided setup.</p>
        <button type="button" className="base-button" onClick={onSetup}>Open guided setup</button>
      </Notice>
    </div>
  );
}

export function Failure({ error, onOpenModel }: { error: string; onOpenModel: () => void }) {
  return (
    <div role="alert">
      {error === "embedding model unavailable" ? (
        <Notice kind="blocked" title="The embedding model is not available">
          <p>rhebok needs it to read your question. Open Settings and press “Test connection” to see what is wrong. Then search again.</p>
          <button type="button" className="base-button" onClick={onOpenModel}>Open Settings</button>
        </Notice>
      ) : (
        <Notice kind="blocked" title="The search did not run"><p>{error}</p></Notice>
      )}
    </div>
  );
}

export function Shortfalls({ ex }: { ex: Explain }) {
  return (
    <>
      {ex.degraded && (
        <Notice kind="review" title="This search ran out of time">
          <p>rhebok left out a step to answer within its time limit, so a note can be missing here.</p>
        </Notice>
      )}
      {ex.vectors_unavailable && (
        <Notice kind="review" title="Search by meaning is not ready">
          <p>
            This part of the index is still empty. Until it is filled, rhebok can score only your saved memories, so it leaves out every other note
            that it finds by word. If no index run is busy, run <code>rhebok index --backfill</code>.
          </p>
        </Notice>
      )}
      {ex.memory_unavailable && (
        <Notice kind="review" title="Your saved memories were left out">
          {ex.memory_unavailable.includes("rhebok restart") ? (
            <p>A newer rhebok wrote them than the one that runs this page. Run <code>rhebok restart</code>. If that does not help, run <code>rhebok update</code>.</p>
          ) : (
            <p>rhebok could not open them. Run <code>rhebok memory rebuild</code>, then search again.</p>
          )}
        </Notice>
      )}
    </>
  );
}
