import type { Memory } from "../api";
import { count, written } from "../components";
import { shortDay } from "../dates";
import { appliesTo, FILTER_NAME, firstLine, kindName, KINDS } from "./words";

export type Filter = { kind: string; project: string; words: string };

export function MemoryFilter({ filter, projects, onChange }: { filter: Filter; projects: [string, string][]; onChange: (change: Partial<Filter>) => void }) {
  return (
    <div className="memory-filter">
      <div className="base-tabs" role="group" aria-label="Kind of memory">
        {["all", ...KINDS].map((kind) => (
          <button key={kind} type="button" aria-current={kind === filter.kind} onClick={() => onChange({ kind })}>{FILTER_NAME[kind]}</button>
        ))}
      </div>
      <div className="memory-narrow-down">
        {projects.length > 1 && (
          <select className="base-field" aria-label="Project" value={filter.project} onChange={(e) => onChange({ project: e.target.value })}>
            <option value="all">All, whatever the project</option>
            {projects.map(([path, name]) => <option key={path} value={path}>{path === "" ? "Those for every project" : name}</option>)}
          </select>
        )}
        <input className="base-field" type="search" aria-label="Filter by words or id" placeholder="Filter by words or id" value={filter.words} onChange={(e) => onChange({ words: e.target.value })} />
      </div>
    </div>
  );
}

export function MemoryList({ shown, all, projects, selectedId, locked, onOpen }: { shown: Memory[]; all: number; projects: [string, string][]; selectedId: string | null; locked: boolean; onOpen: (id: string) => void }) {
  const names = new Map(projects);
  return (
    <div className="memory-list">
      <p className="base-note base-quiet base-tabular" role="status">
        {shown.length === all ? count(all, "memory", "memories") : `${written(shown.length)} of ${count(all, "memory", "memories")}`}
      </p>
      <ul className="rows">
        {shown.map((m) => (
          <li key={m.id}>
            <button type="button" className="memory-row" data-memory={m.id} aria-current={m.id === selectedId} disabled={locked} onClick={() => onOpen(m.id)}>
              <span className="memory-text" dir="auto">{firstLine(m.text)}</span>
              <span className="base-note base-quiet">{kindName(m.facts.kind)}, <bdi>{appliesTo(m, names)}</bdi>, {shortDay(m.facts.created)}</span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
