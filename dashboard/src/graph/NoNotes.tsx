import { EMPTY } from "../drawings";
import { useIndexRunner, type IndexRunner } from "../indexRun";
import { IndexStatus } from "../RunStatus";

function ReadsThemNow({ runner }: { runner: IndexRunner }) {
  return (
    <>
      <h2 className="base-part">rhebok reads your notes now</h2>
      <p>The graph appears here when the index run is finished.</p>
      <IndexStatus runner={runner} />
    </>
  );
}

function HowToStart({ onAddSource, onSetup }: { onAddSource: () => void; onSetup: () => void }) {
  return (
    <>
      <h2 className="base-part">No notes are indexed yet</h2>
      <p>rhebok draws the graph from the folders that it indexes. The guided setup picks your folders, connects your coding agents and runs the first index.</p>
      <div className="acts">
        <button type="button" className="base-button base-button-main" onClick={onSetup}>Open guided setup</button>
        <button type="button" className="base-button" onClick={onAddSource}>Add a folder</button>
      </div>
      <p className="base-note base-quiet">“Add a folder” opens Settings, at Sources. In a terminal: add the folder to <code>sources</code> in <code>config.toml</code>, then run <code>rhebok index</code>.</p>
    </>
  );
}

export function NoNotes({ isAlone, onAddSource, onSetup }: { isAlone: boolean; onAddSource: () => void; onSetup: () => void }) {
  const runner = useIndexRunner();
  return (
    <div className="base-empty graph-empty" data-alone={isAlone}>
      {isAlone && <div className="base-empty-art" aria-hidden="true" dangerouslySetInnerHTML={EMPTY} />}
      <div className="base-empty-words">
        {runner.isBusy ? <ReadsThemNow runner={runner} /> : <HowToStart onAddSource={onAddSource} onSetup={onSetup} />}
      </div>
    </div>
  );
}
