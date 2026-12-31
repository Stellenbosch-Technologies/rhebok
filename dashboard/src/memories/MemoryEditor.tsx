import type { ReactNode, Ref } from "react";
import type { Memory } from "../api";
import { Confirm } from "../components";
import { moment } from "../dates";
import { Notice } from "../Notice";
import { Press } from "../Press";
import { WithCode } from "../WithCode";
import type { Draft } from "./draft";
import { NotesThatFit } from "./NotesThatFit";
import { hasOwnTitle, kindName, KINDS, MEANS, SAVED_BY } from "./words";

export type Busy = { op: "save" | "delete"; label: string } | null;

export type NotDone = { title: string; words: string };

type Props = {
  heading: Ref<HTMLHeadingElement>;
  draft: Draft;
  memory: Memory | null;
  isChanged: boolean;
  busy: Busy;
  failure: NotDone | null;
  leaving: ReactNode;
  news: ReactNode;
  isDeleting: boolean;
  onEdit: (change: Partial<Draft>) => void;
  onSave: () => void;
  onClose: () => void;
  onAskToDelete: (isOpen: boolean) => void;
  onDelete: () => void;
  onGone: () => void;
};

function Applies({ draft, locked, onEdit }: { draft: Draft; locked: boolean; onEdit: Props["onEdit"] }) {
  return (
    <fieldset className="field">
      <legend className="field-name">Applies to</legend>
      <div className="checks">
        <label className="check"><input type="radio" name="applies-to" checked={draft.global} onChange={() => onEdit({ global: true })} disabled={locked} />Every project</label>
        <label className="check"><input type="radio" name="applies-to" checked={!draft.global} onChange={() => onEdit({ global: false })} disabled={locked} />One project</label>
      </div>
      {!draft.global && (
        <input className="base-field base-code" aria-label="Folder of the project" placeholder="/path/to/the/project" value={draft.scope} onChange={(e) => onEdit({ scope: e.target.value })} disabled={locked} />
      )}
    </fieldset>
  );
}

function Facts({ memory }: { memory: Memory }) {
  return (
    <dl className="facts">
      {hasOwnTitle(memory) && (
        <>
          <dt>Title</dt>
          <dd dir="auto">{memory.title}</dd>
        </>
      )}
      <dt>Saved</dt>
      <dd>{moment(memory.facts.created)}</dd>
      <dt>Saved by</dt>
      <dd>{SAVED_BY[memory.facts.origin] ?? memory.facts.origin}</dd>
      <dt>Id</dt>
      <dd className="base-code">{memory.id}</dd>
      {memory.facts.session && (
        <>
          <dt>Session</dt>
          <dd className="base-code">{memory.facts.session}</dd>
        </>
      )}
    </dl>
  );
}

export function MemoryEditor(props: Props) {
  const { heading, draft, memory, isChanged, busy, failure, leaving, news, isDeleting, onEdit, onSave, onClose, onAskToDelete, onDelete, onGone } = props;
  const locked = busy !== null;
  return (
    <section className="base-panel memory-editor stays-in-view" aria-labelledby="memory-editor-title">
      <button type="button" className="text-button memory-back" onClick={onClose} disabled={locked}>Back to the list</button>
      <header className="part-head">
        <h2 className="base-part" id="memory-editor-title" tabIndex={-1} ref={heading}>{memory ? `Change this ${kindName(memory.facts.kind).toLowerCase()}` : "New memory"}</h2>
        <button type="button" className="text-button memory-close" onClick={onClose} disabled={locked}>Close</button>
      </header>
      {leaving}
      {isChanged && !leaving && <p className="base-note base-quiet">Not saved yet.</p>}
      <div className="fields">
        <label className="field">
          <span className="field-name">Text</span>
          <textarea className="base-field" rows={5} value={draft.text} onChange={(e) => onEdit({ text: e.target.value })} readOnly={locked} />
          <span className="base-note base-quiet base-tabular">{draft.text.trim().length} characters</span>
        </label>
        <label className="field">
          <span className="field-name">Kind</span>
          <select className="base-field" value={draft.kind} onChange={(e) => onEdit({ kind: e.target.value })} disabled={locked}>
            {KINDS.map((kind) => <option key={kind} value={kind}>{kindName(kind)}: {MEANS[kind]}</option>)}
          </select>
        </label>
        <Applies draft={draft} locked={locked} onEdit={onEdit} />
        <label className="field">
          <span className="field-name">Confidence</span>
          <input className="base-field memory-number" type="number" min={0} max={100} step={1} value={draft.confidence} onChange={(e) => onEdit({ confidence: e.target.value })} disabled={locked} />
          <span className="base-note base-quiet">From 0 to 100. A memory that an agent saves needs the confidence that is set in Settings, under Memory.</span>
        </label>
      </div>
      {failure && <div role="alert"><Notice kind="blocked" title={failure.title}><p><WithCode>{failure.words}</WithCode></p></Notice></div>}
      <div className="memory-news" role="status">{news}</div>
      <div className="acts">
        <Press look="main" isOff={locked} onPress={onSave}>{busy?.op === "save" ? "Saving…" : "Save"}</Press>
        {memory && <Press isOff={locked} aria-expanded={isDeleting} onPress={() => onAskToDelete(!isDeleting)}>{busy?.op === "delete" ? "Deleting…" : "Delete"}</Press>}
      </div>
      {memory && isDeleting && (
        <Confirm title={`Delete “${memory.title}”?`} yes="Delete it" no="Keep it" isBusy={locked} onYes={onDelete} onNo={() => onAskToDelete(false)}>
          It is saved nowhere else, so you cannot undo this.
        </Confirm>
      )}
      {memory && <Facts memory={memory} />}
      {memory && <NotesThatFit key={`${memory.id} ${memory.text}`} id={memory.id} isOff={locked} onGone={onGone} />}
    </section>
  );
}
