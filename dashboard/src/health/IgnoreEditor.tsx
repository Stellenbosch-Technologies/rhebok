import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { getConfig, previewIgnore, reasonOf, saveConfig, type IgnorePreview, type Skip } from "../api";
import { Notice } from "../Notice";
import { count, written } from "../components";
import { Press } from "../Press";
import { suggestionsFor } from "./skips";

type Looked = { entry: string; preview: IgnorePreview | null };

const HOW = "A name skips every file and folder with that name. A path skips that file, or that folder with all that is in it. A pattern such as *.tmp or drafts/**/*.md skips every path that fits it.";

async function addToIgnoreList(entry: string): Promise<string | null> {
  for (let attempt = 0; attempt < 2; attempt++) {
    const state = await getConfig();
    const current = state.effective.ignore ?? [];
    if (current.includes(entry)) return null;
    const r = await saveConfig(state.etag, { set: { ignore: [...current, entry] } });
    if (r.kind === "saved") return null;
    if (r.kind === "invalid") return r.errors.map((e) => e.message).join(" ") || r.error;
  }
  return "Something else changed config.toml at the same time. Try again.";
}

function whatItHides({ matches, of }: IgnorePreview): string {
  return `This hides ${written(matches)} of the ${count(of, "skipped file")} listed here. The next index run also leaves out notes and sessions that fit it.`;
}

export function IgnoreEditor({ items, onCancel, onAdded }: { items: Skip[]; onCancel: () => void; onAdded: (pattern: string) => void }) {
  const suggestions = useMemo(() => suggestionsFor(items), [items]);
  const [pattern, setPattern] = useState(suggestions[0]?.pattern ?? "");
  const [looked, setLooked] = useState<Looked | null>(null);
  const [isSaving, setIsSaving] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const box = useRef<HTMLFieldSetElement>(null);
  const entry = pattern.trim();
  const isLooking = entry !== "" && looked?.entry !== entry;
  const preview = isLooking || entry === "" ? null : looked?.preview ?? null;

  useLayoutEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    box.current?.querySelector("input")?.focus();
    return () => {
      if (box.current?.contains(document.activeElement)) before?.focus();
    };
  }, []);

  useEffect(() => {
    if (!entry) return;
    let live = true;
    const t = setTimeout(() => {
      previewIgnore(entry).catch(() => null).then((preview) => live && setLooked({ entry, preview }));
    }, 250);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [entry]);

  const add = async () => {
    setIsSaving(true);
    setFailure(null);
    try {
      const refusal = await addToIgnoreList(entry);
      if (refusal === null) onAdded(entry);
      else setFailure(refusal);
    } catch (e) {
      setFailure(reasonOf(e));
    } finally {
      setIsSaving(false);
    }
  };

  return (
    <fieldset className="field health-ignore" data-testid="ignore-editor" ref={box}>
      <legend className="field-name">What must rhebok ignore?</legend>
      {suggestions.length > 0 && (
        <div className="checks">
          {suggestions.map((s) => (
            <label className="check" key={s.pattern}><input type="radio" name="ignore" checked={pattern === s.pattern} onChange={() => setPattern(s.pattern)} />{s.label}</label>
          ))}
        </div>
      )}
      <input className="base-field base-code" aria-label="Name, path or pattern to ignore" aria-describedby="ignore-preview" aria-invalid={preview?.error ? true : undefined} value={pattern} onChange={(e) => setPattern(e.target.value)} />
      <p className="base-note base-quiet" id="ignore-preview" data-testid="ignore-preview" role="status">{preview?.error ?? (preview ? whatItHides(preview) : isLooking ? "rhebok looks at what this hides…" : HOW)}</p>
      <div role="alert">{failure && <Notice kind="blocked" title="The ignore list is not changed"><p>{failure}</p></Notice>}</div>
      <div className="acts">
        <Press isOff={!entry || !!preview?.error || isSaving} onPress={add}>{isSaving ? "Adding…" : "Add to the ignore list"}</Press>
        <Press look="text" isOff={isSaving} onPress={onCancel}>Cancel</Press>
      </div>
    </fieldset>
  );
}
