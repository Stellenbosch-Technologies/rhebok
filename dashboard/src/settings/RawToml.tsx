import { useState } from "react";
import { parse as parseToml, stringify as stringifyToml } from "smol-toml";
import type { TomlTable } from "../api";
import { CopyButton } from "../components";
import { Group, type Ctx } from "./fields";
import { useNextFocus } from "./focus";
import { diff, fieldId, isTable, withPending, type Pending } from "./model";

export function RawToml({ ctx, onApply }: { ctx: Ctx; onApply: (next: Pending) => void }) {
  const file = ctx.state.file;
  const mirror = file === null ? "" : stringifyToml(withPending(file, ctx.pending));
  const [draft, setDraft] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const focusNext = useNextFocus();
  const text = draft ?? mirror;
  const close = () => {
    setProblem(null);
    setDraft(null);
    focusNext(() => document.getElementById(fieldId("raw")));
  };
  const apply = () => {
    if (draft === null || file === null) return;
    let parsed: unknown;
    try {
      parsed = parseToml(draft);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
      return;
    }
    if (!isTable(parsed)) return;
    onApply(diff(file, parsed as TomlTable));
    close();
  };
  if (file === null) {
    return (
      <Group title="The file itself" path="raw">
        <p>rhebok cannot read config.toml, so you cannot change it here. Correct it by hand: <code>{ctx.state.path}</code>. The error stands at the top of this page.</p>
      </Group>
    );
  }
  return (
    <Group title="The file itself" path="raw" aside={<CopyButton text={text} name="the text of config.toml" main />}>
      <p>These are the keys that <code>config.toml</code> sets, with your unsaved changes in them. Your comments are not shown, and they stay in the file when you save.</p>
      <textarea
        className="base-field base-code settings-raw"
        value={text}
        onChange={(e) => setDraft(e.target.value)}
        readOnly={ctx.locked}
        spellCheck={false}
        rows={Math.min(30, Math.max(8, text.split("\n").length + 1))}
        aria-label="The text of config.toml"
        aria-describedby="settings-raw-words"
        aria-invalid={problem !== null}
      />
      <div id="settings-raw-words">
        <div role="alert">{problem && <p className="settings-error" data-status="blocked"><span className="base-icon" aria-hidden="true" /><span>This is not correct TOML: {problem}</span></p>}</div>
        <p className="base-note base-quiet">“Apply to form” makes unsaved changes of what you typed. rhebok checks them, and you save them like any other.</p>
      </div>
      <div className="acts">
        <button type="button" className="base-button" onClick={apply} disabled={draft === null || ctx.locked}>Apply to form</button>
        <button type="button" className="base-button" onClick={close} disabled={draft === null}>Undo<span className="unseen"> what you typed in the text</span></button>
      </div>
    </Group>
  );
}
