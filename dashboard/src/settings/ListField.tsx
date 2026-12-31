import { useRef, useState, type ReactNode } from "react";
import { checkConfig, type ConfigState, type FieldError } from "../api";
import { Status } from "../components";
import { WithCode } from "../WithCode";
import { describedBy, GroupedField, type Ctx } from "./fields";
import { useNextFocus } from "./focus";
import { fieldId, toPatch, valueOf, type Pending } from "./model";
import { sentence } from "./names";
import { useVerdict, type Validate } from "./useVerdict";

type Props = {
  ctx: Ctx;
  path: string;
  hint: ReactNode;
  empty: string;
  addName: string;
  addLabel: string;
  placeholder: string;
  validate?: Validate;
  isMissing?: (item: string) => boolean;
};

export const listOf = (v: unknown): string[] => (Array.isArray(v) ? v.map(String) : []);

const withoutLastSlash = (path: string) => path.replace(/(.)\/+$/, "$1");

export function isAboutSource({ path, message }: FieldError, source: string): boolean {
  const named = message.split("`")[1];
  if (path !== "sources" || named === undefined) return false;
  const [there, wanted] = [named, source].map(withoutLastSlash);
  return wanted.startsWith("~") ? there.endsWith(wanted.slice(1)) : there === wanted;
}

export function sourceProblem(state: ConfigState, pending: Pending) {
  return async (candidate: string, list: string[]): Promise<string | null> => {
    if (!candidate.startsWith("/") && !candidate.startsWith("~")) {
      return "Use an absolute path, or one that starts with ~/.";
    }
    const { errors } = await checkConfig(toPatch({ ...pending, sources: [...list, candidate] }));
    const mine = errors.find((e) => isAboutSource(e, candidate));
    return mine ? mine.message.replace(", and `rhebok index` refuses to run until it does", "") : null;
  };
}

export function ListField({ ctx, path, hint, empty, addName, addLabel, placeholder, validate, isMissing }: Props) {
  const list = listOf(valueOf(ctx.state, ctx.pending, path));
  const [candidate, setCandidate] = useState("");
  const [answer, setAnswer] = useState("");
  const rows = useRef<HTMLUListElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const focusNext = useNextFocus();
  const trimmed = candidate.trim();
  const { isChecking, problem } = useVerdict(trimmed, list, validate);
  const isDuplicate = list.includes(trimmed);
  const isRefused = isDuplicate || problem !== null;
  const wordsId = `${fieldId(path)}-verdict`;

  const add = () => {
    if (ctx.locked || trimmed === "" || isRefused || isChecking) return;
    ctx.set(path, [...list, trimmed]);
    setCandidate("");
    setAnswer(`${trimmed} is in the list now.`);
    focusNext(() => field.current);
  };
  const remove = (at: number) => {
    const left = list.filter((_, place) => place !== at);
    ctx.set(path, left);
    setAnswer(left.includes(list[at]) ? `${list[at]} is removed once, and is still in the list.` : `${list[at]} is not in the list any more.`);
    focusNext(() => rows.current?.querySelectorAll("button")[Math.min(at, left.length - 1)] ?? document.getElementById(fieldId(path)));
  };

  return (
    <GroupedField ctx={ctx} path={path} hint={hint}>
      {list.length === 0 && <p className="base-quiet">{empty}</p>}
      <ul className="rows settings-list" ref={rows} hidden={list.length === 0}>
        {list.map((item, place) => (
          <li key={`${place}:${item}`} data-item={item}>
            <code>{item}</code>
            {isMissing?.(item) && <Status is="blocked">Missing</Status>}
            <button type="button" className="text-button" onClick={() => remove(place)} disabled={ctx.locked}>Remove<span className="unseen"> {item}</span></button>
          </li>
        ))}
      </ul>
      <div className="settings-add">
        <input
          ref={field}
          name={path}
          className="base-field"
          value={candidate}
          onChange={(e) => { setCandidate(e.target.value); setAnswer(""); }}
          onKeyDown={(e) => e.key === "Enter" && add()}
          placeholder={placeholder}
          disabled={ctx.locked}
          spellCheck={false}
          autoCapitalize="off"
          aria-label={addName}
          aria-invalid={isRefused}
          aria-describedby={`${wordsId} ${describedBy(path)}`}
        />
        <button type="button" className="base-button" onClick={add} disabled={ctx.locked || trimmed === "" || isRefused || isChecking}>{addLabel}</button>
      </div>
      <div role="status" id={wordsId} className="base-note">
        {isChecking && <p className="base-quiet">Checking…</p>}
        {isDuplicate && <p className="settings-error" data-status="blocked"><span className="base-icon" aria-hidden="true" />This is in the list already.</p>}
        {problem && <p className="settings-error" data-status="blocked" data-testid={`${path}-candidate-error`}><span className="base-icon" aria-hidden="true" /><span><WithCode>{sentence(problem)}</WithCode></span></p>}
        {!isChecking && !isRefused && <span className="unseen">{answer}</span>}
      </div>
    </GroupedField>
  );
}
