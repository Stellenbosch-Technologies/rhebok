import type { ReactNode } from "react";
import { written } from "../components";
import type { Graph } from "../api";
import { Busy } from "./Busy";

export type Shows = { sessions: boolean; names: boolean; minDocs: number };

const MIN_DOCS_CHOICES = [1, 2, 3, 5, 10];

function LeastNotes({ minDocs, onChange }: { minDocs: number; onChange: (n: number) => void }) {
  return (
    <span className="graph-least">
      in at least
      <select className="base-field" data-testid="min-docs" aria-label="Show names that are in at least this many notes" value={minDocs} onChange={(e) => onChange(Number(e.target.value))}>
        {MIN_DOCS_CHOICES.map((n) => <option key={n} value={n}>{n}</option>)}
      </select>
      {minDocs === 1 ? "note" : "notes"}
    </span>
  );
}

export function Controls({ graph, sessions, shows, isReading, find, onChange }: { graph: Graph; sessions: number; shows: Shows; isReading: boolean; find: ReactNode; onChange: (change: Partial<Shows>) => void }) {
  const isCapped = graph.entities_total > graph.entities_shown;
  return (
    <div className="graph-controls">
      {find}
      <label className="check">
        <input type="checkbox" data-testid="toggle-sessions" checked={shows.sessions} onChange={(e) => onChange({ sessions: e.target.checked })} />
        Past sessions ({written(sessions)})
      </label>
      <div className="graph-names" data-testid="entity-controls">
        <label className="check">
          <input type="checkbox" data-testid="toggle-entities" checked={shows.names} onChange={(e) => onChange({ names: e.target.checked })} />
          Names ({written(graph.entities.length)})
        </label>
        {shows.names && <LeastNotes minDocs={shows.minDocs} onChange={(minDocs) => onChange({ minDocs })} />}
        <div role="status">{isReading && <Busy>Reading the graph again…</Busy>}</div>
        {shows.names && isCapped && <span className="base-note base-quiet" data-testid="entities-capped">The {written(graph.entities_shown)} most used of {written(graph.entities_total)}</span>}
      </div>
    </div>
  );
}
