import { useState, type ReactNode } from "react";
import type { Skip, SkipKind } from "../api";
import { CopyButton, count, written } from "../components";
import { Press } from "../Press";
import { errorOf, KINDS, shortPath } from "./skips";

const SHOWN_AT_FIRST = 50;

type Editor = { isFor: (key: string) => boolean; open: (key: string) => void; show: (items: Skip[]) => ReactNode };

function SkippedFile({ item, editor }: { item: Skip; editor: Editor }) {
  const [isOpen, setIsOpen] = useState(false);
  const { project, shown } = shortPath(item.path);
  const error = errorOf(item);
  return (
    <li className="health-file" data-group>
      <div className="health-line">
        <button type="button" className="health-open" aria-expanded={isOpen} onClick={() => setIsOpen(!isOpen)}>
          <span className="base-code">{shown}</span>
          {(project || error) && <span className="base-quiet">{[project && `Session in ${project}`, error].filter(Boolean).join(". ")}</span>}
        </button>
        <span className="health-acts">
          <Press look="text" onPress={() => editor.open(item.path)}>Ignore<span className="unseen"> {shown}</span></Press>
          <CopyButton text={item.path} name={`the path of ${shown}`} />
        </span>
      </div>
      {isOpen && (
        <dl className="facts">
          <dt>Path</dt>
          <dd className="base-code">{item.path}</dd>
          <dt>Reason</dt>
          <dd className="health-reason">{item.detail || "rhebok did not write down a reason."}</dd>
        </dl>
      )}
      {editor.isFor(item.path) && editor.show([item])}
    </li>
  );
}

type Props = {
  kind: SkipKind;
  items: Skip[];
  isFiltered: boolean;
  isOpen: boolean;
  isWhole: boolean;
  onToggle: () => void;
  onShowAll: () => void;
  editor: Editor;
  onOpenSetting: (key: string) => void;
};

export function SkippedGroup({ kind, items, isFiltered, isOpen, isWhole, onToggle, onShowAll, editor, onOpenSetting }: Props) {
  const { title, explain } = KINDS[kind];
  const isExpanded = isOpen || isFiltered;
  const shown = isWhole ? items : items.slice(0, SHOWN_AT_FIRST);
  const key = `group:${kind}`;
  return (
    <li className="health-group" data-skip-group={kind} data-group>
      <div className="health-line">
        <div className="health-words">
          <h3 className="field-name">{title}</h3>
          <p>{explain}</p>
          {isFiltered
            ? <p className="base-note">{count(items.length, "file")}</p>
            : <Press look="text" aria-expanded={isOpen} onPress={onToggle}>{isOpen ? "Hide" : "Show"} {count(items.length, "file")}<span className="unseen">: {title}</span></Press>}
        </div>
        <div className="acts">
          {(kind === "scanned" || kind === "ocr_empty") && <Press onPress={() => onOpenSetting("pdf.ocr")}>Settings for OCR</Press>}
          <Press onPress={() => editor.open(key)}>{items.length === 1 ? "Ignore it" : `Ignore all ${written(items.length)}`}<span className="unseen">: {title}</span></Press>
        </div>
      </div>
      {editor.isFor(key) && editor.show(items)}
      {isExpanded && <ul className="health-files">{shown.map((item) => <SkippedFile key={item.path + item.detail} item={item} editor={editor} />)}</ul>}
      {isExpanded && shown.length < items.length && <Press look="text" onPress={onShowAll}>Show all {written(items.length)}<span className="unseen"> files: {title}</span></Press>}
    </li>
  );
}
