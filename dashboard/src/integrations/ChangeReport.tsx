import type { Ref } from "react";
import type { AgentChange } from "../api";
import { Notice } from "../Notice";
import { WithCode } from "../WithCode";
import { withCapital } from "../words";
import type { Outcome } from "./agents";
import { Path } from "./Path";

type Reported = { outcome: Outcome; name: string; needsRepair?: boolean; onClose?: () => void };

const NO_CHANGE: AgentChange = { files: [], backups: [], notes: [] };

function whatHappened({ action }: Outcome, change: AgentChange, name: string, needsRepair: boolean): string {
  const isUntouched = change.files.length === 0 && change.notes.length === 0;
  if (needsRepair) return `${isUntouched ? "Nothing changed, and" : "rhebok wrote its entry, but"} ${name} still needs repair`;
  if (action === "connect") return isUntouched ? `${name} was connected already, so nothing changed` : `rhebok connected ${name}`;
  return isUntouched ? `${name} had nothing from rhebok, so nothing changed` : `rhebok disconnected ${name}`;
}

function Paths({ label, paths }: { label: string; paths: string[] }) {
  if (paths.length === 0) return null;
  return (
    <div>
      <dt>{label}</dt>
      {paths.map((path) => <dd key={path} className="base-code"><Path>{path}</Path></dd>)}
    </div>
  );
}

function Failure({ outcome, name, needsRepair, onClose }: Reported) {
  return (
    <Notice kind="blocked" title={`rhebok could not ${needsRepair && outcome.action === "connect" ? "repair" : outcome.action} ${name}`} testid="agent-error" onClose={onClose}>
      <p><WithCode>{outcome.error ?? ""}</WithCode></p>
      {outcome.unparseable && <p>Nothing was written: the file is exactly as it was. Correct it by hand, then try again.</p>}
    </Notice>
  );
}

function Change({ outcome, name, onClose }: Reported) {
  const change = outcome.change ?? NO_CHANGE;
  const stillWrong = outcome.action === "connect" ? outcome.agent?.status.reason : undefined;
  return (
    <Notice kind={stillWrong ? "review" : undefined} title={whatHappened(outcome, change, name, stillWrong !== undefined)} testid="agent-change" onClose={onClose}>
      {stillWrong && <p><WithCode>{withCapital(stillWrong)}</WithCode></p>}
      {change.notes.length > 0 && <ul className="agent-list">{change.notes.map((note) => <li key={note}><WithCode>{withCapital(note)}</WithCode></li>)}</ul>}
      {change.files.length + change.backups.length > 0 && (
        <dl className="agent-paths">
          <Paths label={outcome.action === "connect" ? "Files written" : "Files changed or removed"} paths={change.files} />
          <Paths label="Copies of the files as they were" paths={change.backups} />
        </dl>
      )}
    </Notice>
  );
}

export function ChangeReport({ outcome, name, needsRepair, onClose, place }: Omit<Reported, "outcome"> & { outcome?: Outcome; place?: Ref<HTMLDivElement> }) {
  return (
    <div className="agent-report" tabIndex={-1} ref={place}>
      <div role="alert">{outcome?.error !== undefined && <Failure outcome={outcome} name={name} needsRepair={needsRepair} onClose={onClose} />}</div>
      <div role="status">{outcome && outcome.error === undefined && <Change outcome={outcome} name={name} onClose={onClose} />}</div>
    </div>
  );
}
