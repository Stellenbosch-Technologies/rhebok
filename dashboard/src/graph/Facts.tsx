import type { RefObject } from "react";
import type { Graph, Memories } from "../api";
import { DocumentFacts } from "../DocumentFacts";
import { Folded } from "../search/Folded";
import type { Dot, Dots } from "./dots";
import { HEADING, linksOf, NOTHING, type Linked } from "./links";
import { MemoryFacts } from "./MemoryFacts";
import { agentName, kindOf } from "./words";

type Props = {
  heading: RefObject<HTMLHeadingElement | null>;
  graph: Graph;
  dots: Dots;
  chosen: Dot;
  notDrawn: string | null;
  memories: Memories | null;
  readings: number;
  onChoose: (dot: Dot) => void;
  onReadMemories: () => void;
  onClose: () => void;
};

const FIRST = 12;

function Kind({ dot }: { dot: Dot }) {
  return (
    <p className="base-note base-quiet">
      {kindOf(dot)}
      {dot.agent && <span data-agent={dot.agent}> with {agentName(dot.agent)}</span>}
    </p>
  );
}

function LinkedDots({ title, linked, nothing, onChoose }: { title: string; linked: Linked[]; nothing?: string; onChoose: (dot: Dot) => void }) {
  if (linked.length === 0 && !nothing) return null;
  return (
    <section>
      <h3 className="field-name">{title}</h3>
      {linked.length === 0 && <p className="base-note base-quiet">{nothing}</p>}
      {linked.length > 0 && (
        <Folded items={linked} first={FIRST} list="rows">
          {({ id, dot, how }) => (
            <li key={id} className="graph-link">
              {dot ? <button type="button" className="text-button" dir="auto" onClick={() => onChoose(dot)}>{dot.label}</button> : <code className="base-note">{id}</code>}
              {how && <span className="base-note base-quiet">{how}</span>}
            </li>
          )}
        </Folded>
      )}
    </section>
  );
}

function NamesInside({ title, linked, onChoose }: { title: string; linked: Linked[]; onChoose: (dot: Dot) => void }) {
  if (linked.length === 0) return null;
  return (
    <section>
      <h3 className="field-name">{title}</h3>
      <ul className="graph-inside">
        {linked.map(({ id, dot }) => dot && <li key={id}><button type="button" className="text-button" dir="auto" onClick={() => onChoose(dot)}>{dot.label}</button></li>)}
      </ul>
    </section>
  );
}

type OwnProps = { dot: Dot; dots: Dots; memories: Memories | null; memoriesHere: number; onChoose: (dot: Dot) => void; onReadMemories: () => void };

function OwnFacts({ dot, dots, memories, memoriesHere, onChoose, onReadMemories }: OwnProps) {
  if (dot.group === "memory") return <MemoryFacts dot={dot} memories={memories} dots={dots} onChoose={onChoose} onRetry={onReadMemories} />;
  // Chunk/inbound counts used to be rendered here too, from the
  // one-time /api/graph payload fetched on mount — a second,
  // independent copy of the same two numbers `DocumentFacts`
  // below renders from its own per-click fetch. They agreed only
  // by accident: after any re-index while this tab stays open,
  // the two would disagree in one panel. `DocumentFacts` is the
  // shared facts component precisely so a fact is rendered from
  // one source; let it own these.
  if (dot.group === "note" || dot.group === "session") return <DocumentFacts id={dot.id} />;
  if (dot.group !== "project") return null;
  return (
    <dl className="facts">
      <dt>Path</dt>
      <dd><code>{dot.title}</code></dd>
      <dt>Memories</dt>
      <dd>{memoriesHere}</dd>
    </dl>
  );
}

export function Facts({ heading, graph, dots, chosen, notDrawn, memories, readings, onChoose, onReadMemories, onClose }: Props) {
  const { others, tags, names } = linksOf(graph, dots, chosen);
  const isGone = !dots.has(chosen.id);
  return (
    <section className="base-panel graph-facts" aria-labelledby="graph-facts-title">
      <header>
        <div>
          <h2 className="base-part" id="graph-facts-title" dir="auto" tabIndex={-1} ref={heading}>{chosen.title}</h2>
          <Kind dot={chosen} />
          <div role="status">{notDrawn && <p className="base-note">{notDrawn}</p>}</div>
        </div>
        <button type="button" className="text-button" onClick={onClose}>Close<span className="unseen"> the facts of this dot</span></button>
      </header>
      <OwnFacts key={chosen.group === "memory" ? chosen.memory_id : readings} dot={chosen} dots={dots} memories={memories} memoriesHere={others.length} onChoose={onChoose} onReadMemories={onReadMemories} />
      <LinkedDots title={HEADING[chosen.group]} linked={others} nothing={isGone ? undefined : NOTHING[chosen.group]} onChoose={onChoose} />
      <NamesInside title="Tags" linked={tags} onChoose={onChoose} />
      <NamesInside title="Names in it" linked={names} onChoose={onChoose} />
    </section>
  );
}
