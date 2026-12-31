import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { describeError, getReach, type Reach } from "../api";
import { Notice } from "../Notice";
import { Press } from "../Press";
import { WithCode } from "../WithCode";
import { isGone, WAS_GONE } from "./words";

export type FittingNote = NonNullable<Reach["reach"]>[number];
type Near = { isAsking: boolean; notes?: FittingNote[]; failure?: string };

function eachNoteOnce(passages: FittingNote[]): FittingNote[] {
  const best = new Map<string, FittingNote>();
  for (const passage of passages) {
    const before = best.get(passage.doc_id);
    best.set(passage.doc_id, before && before.relevance > passage.relevance ? before : passage);
  }
  return [...best.values()];
}

const onlyItsName = ({ title }: FittingNote): ReactNode => <span dir="auto">{title}</span>;

function CouldNotLook({ reason }: { reason: string }) {
  if (isGone(reason)) return <Notice kind="blocked" title={WAS_GONE} />;
  return <Notice kind="blocked" title="rhebok could not look for notes"><p><WithCode>{reason}</WithCode></p></Notice>;
}

type Props = { id: string; isOff?: boolean; nameOf?: (note: FittingNote) => ReactNode; onGone?: () => void };

export function NotesThatFit({ id, isOff = false, nameOf = onlyItsName, onGone }: Props) {
  const [near, setNear] = useState<Near>({ isAsking: false });
  const heading = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => {
    if (near.notes && document.activeElement === document.body) heading.current?.focus({ preventScroll: true });
  }, [near.notes]);

  const ask = async () => {
    setNear({ isAsking: true });
    const answer: Omit<Near, "isAsking"> = await getReach(id).then(
      (r) => (r.error ? { failure: r.error } : { notes: eachNoteOnce(r.reach ?? []) }),
      (e) => ({ failure: describeError(e) }),
    );
    setNear({ isAsking: false, ...answer });
    if (answer.failure && isGone(answer.failure)) onGone?.();
  };

  const hasTwin = ({ doc_id, title }: FittingNote) => near.notes?.some((other) => other.title === title && other.doc_id !== doc_id);

  return (
    <>
      {!near.notes && <Press look="text" isOff={near.isAsking || isOff} onPress={ask}>{near.isAsking ? "Looking for notes…" : "Show the notes that fit this memory"}</Press>}
      <div role="status">
        {near.failure && <CouldNotLook reason={near.failure} />}
        {near.notes && (
          <section>
            <h3 className="field-name" tabIndex={-1} ref={heading}>Notes that fit this memory</h3>
            {near.notes.length === 0 && <p className="base-note base-quiet">No note fits it.</p>}
            <ul className="rows">
              {near.notes.map((note) => (
                <li key={note.doc_id} className="memory-near">
                  <div>
                    {nameOf(note)}
                    {hasTwin(note) && <div className="base-note base-quiet base-code">{note.uri}</div>}
                  </div>
                  <span className="base-note base-quiet base-number">Relevance {note.relevance.toFixed(3)}</span>
                </li>
              ))}
            </ul>
          </section>
        )}
      </div>
    </>
  );
}
