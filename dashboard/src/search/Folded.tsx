import { useRef, useState, type ReactNode } from "react";
import { flushSync } from "react-dom";

type Props<T> = { items: T[]; first: number; above?: number; list?: string; children: (item: T) => ReactNode };

export function Folded<T>({ items, first, above = 0, list, children }: Props<T>) {
  const [all, setAll] = useState(false);
  const shown = useRef<HTMLUListElement>(null);
  const rest = items.length > first + 1 ? items.length - first : 0;
  const toggle = () => {
    flushSync(() => setAll(!all));
    if (!all) shown.current?.children[first]?.querySelector("button")?.focus();
  };
  return (
    <>
      <ul className={list} ref={shown}>{(rest > 0 && !all ? items.slice(0, first) : items).map(children)}</ul>
      {rest > 0 && (
        <button type="button" className="base-link folded" aria-expanded={all} onClick={toggle}>
          {all ? `Show only the first ${above + first}` : `Show the other ${rest}`}
        </button>
      )}
    </>
  );
}
