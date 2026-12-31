import type { Memories, Memory } from "../api";
import { moment } from "../dates";
import { Failure } from "../Failure";
import { NotesThatFit, type FittingNote } from "../memories/NotesThatFit";
import { SAVED_BY } from "../memories/words";
import type { Dot, Dots } from "./dots";

function Facts({ facts }: Pick<Memory, "facts">) {
  return (
    <dl className="facts">
      <dt>Saved</dt>
      <dd>{moment(facts.created)}</dd>
      <dt>Saved by</dt>
      <dd>{SAVED_BY[facts.origin] ?? facts.origin}</dd>
      <dt>Applies to</dt>
      <dd>{facts.project ? <code>{facts.project}</code> : "Every project"}</dd>
      <dt>Confidence</dt>
      <dd>{facts.confidence} of 100</dd>
      {facts.session && (
        <>
          <dt>Session</dt>
          <dd><code>{facts.session}</code></dd>
        </>
      )}
    </dl>
  );
}

export function MemoryFacts({ dot, memories, dots, onChoose, onRetry }: { dot: Dot; memories: Memories | null; dots: Dots; onChoose: (dot: Dot) => void; onRetry: () => void }) {
  if (!memories || memories.unavailable) {
    return (
      <>
        <Failure reason={memories?.unavailable ?? null} onRetry={onRetry} />
        {!memories && <p className="base-note base-quiet">Loading…</p>}
      </>
    );
  }
  const memory = memories.memories.find((m) => m.id === dot.memory_id);
  if (!memory) return <p className="base-note base-quiet">This memory could not be found.</p>;
  const nameOf = ({ doc_id, title }: FittingNote) => {
    const itsDot = dots.get(doc_id);
    return itsDot ? <button type="button" className="text-button" dir="auto" onClick={() => onChoose(itsDot)}>{title}</button> : <span className="base-note" dir="auto">{title}</span>;
  };
  return (
    <>
      <p className="graph-text" dir="auto">{memory.text}</p>
      <Facts facts={memory.facts} />
      <NotesThatFit key={memory.text} id={memory.id} nameOf={nameOf} />
    </>
  );
}
