import { PALETTE } from "../api";
import { count } from "../components";
import { GROUPS, type Dot } from "./dots";
import { agentsOf, counted, howMany } from "./words";

export function Legend({ all, drawn, highlight }: { all: Dot[]; drawn: Dot[]; highlight: Set<string> }) {
  const agents = agentsOf(all);
  const found = drawn.filter((dot) => highlight.has(dot.id)).length;
  return (
    <div className="graph-legend base-note base-tabular" role="status">
      <ul>
        {GROUPS.map((group) => ({ group, n: howMany(all, group), isDrawn: howMany(drawn, group) > 0 })).filter(({ n }) => n > 0).map(({ group, n, isDrawn }) => (
          <li key={group} data-kind={group}>
            <span className="graph-dot" style={{ background: PALETTE[group] }} aria-hidden="true" />
            <span>
              {counted(n, group)}
              {group === "session" && agents.length > 1 && ` (${agents.join(", ")})`}
              {!isDrawn && ", not shown"}
            </span>
          </li>
        ))}
        {found > 0 && <li data-kind="found"><span className="graph-dot graph-ring" aria-hidden="true" /><span>{count(found, "dot")} that your last search found</span></li>}
      </ul>
    </div>
  );
}
