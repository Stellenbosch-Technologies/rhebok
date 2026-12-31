import { useEffect, useRef, useState } from "react";
import { type ConfigState, describeError, getConfig, reasonOf, saveConfig } from "../api";
import { Path } from "../integrations/Path";
import { useLookAgain } from "../integrations/useLookAgain";
import { LoadFailure, Notice } from "../Notice";
import { Press } from "../Press";
import { useNextFocus } from "../settings/focus";
import { sourceProblem } from "../settings/ListField";
import { useVerdict } from "../settings/useVerdict";
import { WithCode } from "../WithCode";
import { FolderList } from "./FolderList";

const CHANGED_ON_DISK = "The file `config.toml` was changed while this page was open. rhebok has read it again. Look at the list, then save once more.";

export function PickFolders({ onNext, onRecovered }: { onNext: () => void; onRecovered: () => void }) {
  const [state, setState] = useState<ConfigState | null>(null);
  const [loadErr, setLoadErr] = useState<string | null>(null);
  const [list, setList] = useState<string[]>([]);
  const [candidate, setCandidate] = useState("");
  const [added, setAdded] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const place = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const waitsForCheck = useRef<string | null>(null);
  const focusNext = useNextFocus();
  const trimmed = candidate.trim();
  const { isChecking, problem } = useVerdict(trimmed, list, state ? sourceProblem(state, {}) : undefined);

  const load = async (): Promise<boolean> => {
    try {
      const next = await getConfig();
      setState(next);
      setList(next.effective.sources);
      setLoadErr(null);
      return true;
    } catch (e) {
      setLoadErr(describeError(e));
      return false;
    }
  };
  useEffect(() => {
    load();
  }, []);

  const { said, lookAgain } = useLookAgain(load, "Reading your settings…");
  const tryAgain = async () => {
    if (await lookAgain()) onRecovered();
  };

  const isInList = list.includes(trimmed);
  const refusal = isInList ? "This folder is in the list already." : problem;
  const isAdded = trimmed === "" && added !== null;
  const canAdd = trimmed !== "" && !isChecking && !refusal && !saving;
  const add = () => {
    if (!canAdd) return;
    setList([...list, trimmed]);
    setAdded(trimmed);
    setCandidate("");
    field.current?.focus();
  };
  const addWhenChecked = () => {
    waitsForCheck.current = isChecking ? trimmed : null;
    add();
  };
  useEffect(() => {
    if (isChecking || waitsForCheck.current === null) return;
    if (waitsForCheck.current === trimmed) add();
    waitsForCheck.current = null;
  }, [isChecking, trimmed]);
  const remove = (at: number) => {
    if (saving) return;
    const left = list.filter((_, n) => n !== at);
    setList(left);
    focusNext(() => place.current?.querySelectorAll<HTMLElement>("[data-item] button")[Math.min(at, left.length - 1)] ?? field.current);
    setAdded(null);
  };
  const save = async () => {
    if (!state || saving || list.length === 0) return;
    setSaving(true);
    setFailure(null);
    try {
      const r = await saveConfig(state.etag, { set: { sources: list } });
      if (r.kind === "saved") {
        setState(r.state);
        onNext();
      } else if (r.kind === "conflict") {
        setFailure(CHANGED_ON_DISK);
        const next = await getConfig();
        const addedOnDisk = next.effective.sources.filter((folder) => !state.effective.sources.includes(folder) && !list.includes(folder));
        setList([...list, ...addedOnDisk]);
        setState(next);
      } else {
        setFailure(r.error);
      }
    } catch (e) {
      setFailure(reasonOf(e));
    } finally {
      setSaving(false);
    }
  };

  if (!state) {
    return (
      <>
        <p className="base-quiet setup-said" role="status">{loadErr ? said : "Reading your settings…"}</p>
        {loadErr && <LoadFailure what="your settings" reason={loadErr} onRetry={tryAgain} />}
      </>
    );
  }

  return (
    <div className="fields" ref={place}>
      <p>rhebok reads the notes, documents and PDFs in the folders that you add, and in all folders inside them. You can also add one file.</p>
      <div className="field">
        <label className="field-name" htmlFor="setup-folder">Folder to index</label>
        <div className="setup-add">
          <input
            className="base-field base-code"
            id="setup-folder"
            ref={field}
            value={candidate}
            onChange={(e) => setCandidate(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && addWhenChecked()}
            placeholder="~/notes"
            aria-label="folder to index"
            aria-describedby="setup-folder-answer"
            aria-invalid={refusal !== null}
            readOnly={saving}
          />
          <button type="button" className="base-button" onClick={add} disabled={!canAdd}>Add folder</button>
        </div>
        <div className="base-note" id="setup-folder-answer" role="status">
          {refusal && <p className="setup-refusal"><WithCode>{refusal}</WithCode></p>}
          {!refusal && !isChecking && isAdded && <p><Path>{added}</Path> is in the list now.</p>}
          {!refusal && !isChecking && !isAdded && <p className="base-quiet">Write the full path, or a path that starts with <code>~/</code>.</p>}
          {isChecking && <p className="base-quiet" aria-hidden="true">Checking the path…</p>}
        </div>
      </div>
      <FolderList folders={list} locked={saving} onRemove={remove} />
      <div role="alert">{failure && <Notice kind="blocked" title="Nothing was saved"><p><WithCode>{failure}</WithCode></p></Notice>}</div>
      <div className="acts">
        <Press look="main" isOff={saving} disabled={list.length === 0} onPress={save}>{saving ? "Saving…" : "Save and continue"}</Press>
        <Press look="text" isOff={saving} onPress={onNext}>Continue without saving</Press>
      </div>
      <p className="base-note base-quiet">rhebok saves the list in <code>{state.path}</code>, under <code>sources</code>.</p>
    </div>
  );
}
