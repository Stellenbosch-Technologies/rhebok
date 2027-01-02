import { useRef, useState } from "react";
import type { FieldError } from "../api";
import { count } from "../components";
import { Notice } from "../Notice";
import { WithCode } from "../WithCode";
import { useNextFocus } from "./focus";
import { fullNameOf } from "./names";

const FIRST = 5;

export function FileProblems({ errors, isUnreadable, onJump }: { errors: FieldError[]; isUnreadable: boolean; onJump: (path: string) => void }) {
  const [isWhole, setIsWhole] = useState(false);
  const list = useRef<HTMLUListElement>(null);
  const focusNext = useNextFocus();
  if (errors.length === 0 && !isUnreadable) return null;
  const more = isWhole ? 0 : Math.max(0, errors.length - FIRST);
  const showAll = () => {
    setIsWhole(true);
    focusNext(() => list.current?.children[FIRST] as HTMLElement);
  };
  return (
    <Notice kind={isUnreadable ? "blocked" : "review"} testid="file-errors" title={isUnreadable ? "rhebok cannot read config.toml" : `${count(errors.length, "problem")} in config.toml`}>
      <p>
        {isUnreadable
          ? "So rhebok runs on its defaults, and you see those here. Correct the file by hand. Until then you cannot save anything here."
          : `${errors.length === 1 ? "It was" : "They were"} in the file already. You can still save other settings.`}
      </p>
      <ul className="settings-problems" ref={list}>
        {errors.slice(0, errors.length - more).map((e, place) => (
          <li key={place} tabIndex={-1}>
            {e.path && <button type="button" className="text-button" onClick={() => onJump(e.path)}>{fullNameOf(e.path) ?? e.path}</button>}{" "}
            <span>{fullNameOf(e.path) && <code>{e.path}</code>} <WithCode>{e.message}</WithCode>{e.line !== null && `, on line ${e.line}`}</span>
          </li>
        ))}
      </ul>
      {more > 0 && <button type="button" className="text-button" onClick={showAll}>Show the other {count(more, "problem")}</button>}
    </Notice>
  );
}
