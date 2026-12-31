import type { Ref } from "react";
import type { ConfigState, TomlValue } from "../api";
import { Confirm, count } from "../components";
import { Notice } from "../Notice";
import { Press } from "../Press";
import { at, defaultOf, inFile, needsReindex, original, type Pending } from "./model";
import { fullNameOf, sentence, valueInWords } from "./names";

type Props = {
  bar: Ref<HTMLDivElement>;
  state: ConfigState;
  pending: Pending;
  problems: number;
  isChecking: boolean;
  working: string | null;
  isLocked: boolean;
  isPreview: boolean;
  isConflict: boolean;
  failure: string | null;
  onPreview: (isOpen: boolean) => void;
  onSave: () => void;
  onDiscard: () => void;
  onFix: () => void;
  onJump: (path: string) => void;
  onReload: () => void;
  onKeep: () => void;
};

const FEW = 3;

const isList = (v: unknown): v is unknown[] => Array.isArray(v);

function ListChange({ path, before, after }: { path: string; before: unknown[]; after: unknown[] }) {
  const added = after.filter((x) => !before.includes(x));
  const gone = before.filter((x) => !after.includes(x));
  return (
    <>
      {count(after.length, "entry", "entries")}
      {added.length > 0 && <>, with <code>{valueInWords(path, added)}</code></>}
      {gone.length > 0 && <>, without <code>{valueInWords(path, gone)}</code></>}
    </>
  );
}

function Value({ path, of, isDefault }: { path: string; of: unknown; isDefault: boolean }) {
  return <><code>{valueInWords(path, of)}</code>{isDefault && ", the default"}</>;
}

function Preview({ state, pending, onJump }: { state: ConfigState; pending: Pending; onJump: (path: string) => void }) {
  const before = (path: string) => (inFile(state, path) ? <Value path={path} of={at(state.file, path)} isDefault={false} /> : <Value path={path} of={defaultOf(state, path)} isDefault />);
  const after = (path: string, value: TomlValue | null) => {
    const [was, is] = [original(state, path), value ?? defaultOf(state, path)];
    if (isList(was) && isList(is) && Math.max(was.length, is.length) > FEW) return <ListChange path={path} before={was} after={is} />;
    return <Value path={path} of={is} isDefault={value === null} />;
  };
  const isLong = (path: string) => {
    const was = original(state, path);
    return isList(was) && was.length > FEW && count(was.length, "entry", "entries");
  };
  return (
    <div className="settings-preview" data-testid="diff-preview">
      <h2 className="field-name" tabIndex={-1}>rhebok will write this in config.toml</h2>
      <ul className="rows">
        {Object.entries(pending).map(([path, value]) => (
          <li key={path} className="settings-change">
            <span>
              <button type="button" className="text-button" onClick={() => onJump(path)}>{fullNameOf(path) ?? path}</button>
              {fullNameOf(path) && <> <code>{path}</code></>}
            </span>
            <span><span className="base-quiet">Now: </span>{isLong(path) || before(path)}</span>
            <span><span className="base-quiet">New: </span>{after(path, value)}</span>
          </li>
        ))}
      </ul>
      {needsReindex(state, pending) && <p className="base-note">After this the index needs a full re-index. You can start it here.</p>}
    </div>
  );
}

function Question({ changes, isLocked, onReload, onKeep }: { changes: number; isLocked: boolean; onReload: () => void; onKeep: () => void }) {
  const lost = count(changes, "unsaved change");
  return (
    <div className="settings-question" data-testid="conflict">
      <Confirm title="config.toml was changed outside this page, so nothing is saved" yes={`Read the file again and lose ${lost}`} no="Keep my changes" isBusy={isLocked} onYes={onReload} onNo={onKeep}>
        When you keep your changes, the next Save puts them into the new file. What was changed there stays.
      </Confirm>
    </div>
  );
}

export function SaveBar(props: Props) {
  const { bar, state, pending, problems, isChecking, working, isLocked, isPreview, isConflict, failure, onPreview, onSave, onDiscard, onFix, onJump, onReload, onKeep } = props;
  const changes = Object.keys(pending).length;
  const cannotSave = isLocked || isChecking || problems > 0 || state.file === null;
  return (
    <div className="stays-below settings-bar" data-testid="save-bar" ref={bar}>
      {isConflict && <Question changes={changes} isLocked={isLocked} onReload={onReload} onKeep={onKeep} />}
      {failure && <Notice kind="blocked" title="Nothing is saved" testid="settings-notice"><p>{sentence(failure)}</p></Notice>}
      {isPreview && <Preview state={state} pending={pending} onJump={onJump} />}
      {!isConflict && (
        <div className="settings-bar-line">
          <p>
            <b>{count(changes, "unsaved change")}</b>{" "}
            {isChecking && <span className="base-quiet">Checking…</span>}
            {!isChecking && problems > 0 && <button type="button" className="text-button settings-fix" onClick={onFix}>Go to {problems === 1 ? "the problem" : `the first of ${problems} problems`}</button>}
          </p>
          <div className="acts">
            <button type="button" className="base-button" onClick={onDiscard} disabled={isLocked}>Discard</button>
            {isPreview && <button type="button" className="base-button" onClick={() => onPreview(false)} disabled={isLocked}>Back</button>}
            <Press look="main" isOff={working !== null} disabled={working === null && cannotSave} onPress={isPreview ? onSave : () => onPreview(true)}>
              {working ?? (isPreview ? "Write config.toml" : "Save")}
            </Press>
          </div>
        </div>
      )}
    </div>
  );
}
