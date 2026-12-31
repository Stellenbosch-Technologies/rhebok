import { useMemo, useState } from "react";
import type { Skip, SkipKind } from "../api";
import { count, Part, written } from "../components";
import { Notice } from "../Notice";
import { IgnoreEditor } from "./IgnoreEditor";
import { Press } from "../Press";
import { SkippedGroup } from "./SkippedGroup";
import { groupsOf } from "./skips";

type Props = { isIndexed: boolean; skipped: Skip[]; hidden: number; ocrPending: string[]; onChanged: () => void; onOpenSetting: (key: string) => void };

function howMany(isIndexed: boolean, skipped: number, hidden: number, waiting: number): string {
  if (skipped > 0) return `The last index run skipped ${count(skipped, "file")}.`;
  if (waiting > 0) return "The last index run skipped no other file.";
  if (!isIndexed && hidden === 0) return "Nothing is indexed yet, so nothing was skipped.";
  return `The last index run read every file that it found${hidden > 0 ? " and that is not on your ignore list" : ""}.`;
}

const waitForScan = (n: number): string => `${count(n, "scanned PDF")} ${n === 1 ? "waits for text recognition (OCR), so it is" : "wait for text recognition (OCR), so they are"} not in this list. “What is indexed” shows how far that is.`;

function whatFits(words: string, fits: number, all: number): string {
  if (words === "" || all === 0) return "";
  return fits === 0 ? `No skipped file has “${words}” in its path, its reason or its error.` : `${written(fits)} of ${count(all, "file")}`;
}

export function Skipped({ isIndexed, skipped, hidden, ocrPending, onChanged, onOpenSetting }: Props) {
  const [filter, setFilter] = useState("");
  const [editing, setEditing] = useState<string | null>(null);
  const [added, setAdded] = useState<string | null>(null);
  const [open, setOpen] = useState<SkipKind[]>([]);
  const [whole, setWhole] = useState<SkipKind[]>([]);
  const words = filter.trim().toLowerCase();
  const groups = useMemo(() => groupsOf(skipped, words), [skipped, words]);

  const toggle = (kind: SkipKind) => setOpen(open.includes(kind) ? open.filter((other) => other !== kind) : [...open, kind]);

  const onAdded = (pattern: string) => {
    setEditing(null);
    setAdded(pattern);
    onChanged();
  };

  const editor = {
    isFor: (key: string) => editing === key,
    open: (key: string) => setEditing(key),
    show: (items: Skip[]) => <IgnoreEditor items={items} onCancel={() => setEditing(null)} onAdded={onAdded} />,
  };

  return (
    <Part title="What was skipped" testid="skipped-panel">
      <div role="status">
        {added && (
          <Notice title="The ignore list is up to date" testid="ignore-added" onClose={() => setAdded(null)}>
            <p><code>{added}</code> is on it now. Files that fit it are hidden here, and the next index run does not read them.</p>
          </Notice>
        )}
      </div>
      <p>{howMany(isIndexed, skipped.length, hidden, ocrPending.length)}{ocrPending.length > 0 && <span data-testid="ocr-pending"> {waitForScan(ocrPending.length)}</span>}</p>
      {(hidden > 0 || added) && (
        <p className="base-note base-quiet">
          {hidden > 0 && <>Your ignore list hides {written(hidden)} more. </>}
          <Press look="text" onPress={() => onOpenSetting("ignore")}>Open the ignore list</Press>
        </p>
      )}
      {skipped.length > 0 && <input className="base-field health-filter" type="search" aria-label="Filter the skipped files" placeholder="Filter by path, reason or error" value={filter} onChange={(e) => setFilter(e.target.value)} />}
      <p className="base-note base-quiet" role="status">{whatFits(filter.trim(), groups.reduce((sum, { items }) => sum + items.length, 0), skipped.length)}</p>
      {groups.length > 0 && (
        <ul className="rows">
          {groups.map(({ kind, items }) => (
            <SkippedGroup
              key={kind}
              kind={kind}
              items={items}
              isFiltered={words !== ""}
              isOpen={open.includes(kind)}
              isWhole={whole.includes(kind)}
              onToggle={() => toggle(kind)}
              onShowAll={() => setWhole([...whole, kind])}
              editor={editor}
              onOpenSetting={onOpenSetting}
            />
          ))}
        </ul>
      )}
    </Part>
  );
}
