import type { Stats } from "../api";
import { count, Part, written } from "../components";
import { FILTER_NAME, KINDS } from "../memories/words";
import { Press } from "../Press";

const PLACE = Object.fromEntries(KINDS.map((kind, i) => [kind, i]));

export function Saved({ stats, onOpenMemories }: { stats: Stats; onOpenMemories: () => void }) {
  const kinds = Object.entries(stats.memory ?? {}).filter(([, n]) => n > 0).sort(([a], [b]) => (PLACE[a] ?? KINDS.length) - (PLACE[b] ?? KINDS.length));
  const all = kinds.reduce((sum, [, n]) => sum + n, 0);
  return (
    <Part title="Memories" testid="memory-panel" aside={<Press onPress={onOpenMemories}>Open Memories</Press>}>
      {all === 0 && <p>Nothing is saved yet. The lessons and facts that you save are counted here, and so are past sessions.</p>}
      {all > 0 && <p className="health-count"><b>{count(all, "memory", "memories")}</b></p>}
      {all > 0 && (
        <dl className="facts health-kinds">
          {kinds.map(([kind, n]) => <div key={kind}><dt>{FILTER_NAME[kind] ?? kind}</dt><dd className="base-tabular">{written(n)}</dd></div>)}
        </dl>
      )}
    </Part>
  );
}
