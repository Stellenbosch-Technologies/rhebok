import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { count } from "../components";
import type { Dot } from "./dots";
import { kindOf } from "./words";

const MOST = 50;

const byLabel = (a: Dot, b: Dot): number => a.label.localeCompare(b.label, "en-GB", { numeric: true });

const withoutAccents = (text: string): string => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

const LETTER = /[\p{L}\p{N}]/u;

const rank = (label: string, at: number): number => (at === 0 ? 0 : LETTER.test(label[at - 1]) ? 2 : 1);

type Named = { dot: Dot; plain: string };

function matches(dots: Named[], words: string): Dot[] {
  const wanted = withoutAccents(words.trim());
  const found = dots
    .map(({ dot, plain }) => ({ dot, plain, at: plain.indexOf(wanted) }))
    .filter(({ at }) => at >= 0)
    .map(({ dot, plain, at }) => ({ dot, rank: rank(plain, at) }));
  return found.sort((a, b) => a.rank - b.rank).map(({ dot }) => dot);
}

export function FindDot({ dots, notShown, onChoose }: { dots: Dot[]; notShown: string | null; onChoose: (dot: Dot, field: HTMLElement) => void }) {
  const [words, setWords] = useState("");
  const [isOpen, setIsOpen] = useState(false);
  const [at, setAt] = useState(0);
  const field = useRef<HTMLInputElement>(null);
  const id = useId();
  const sorted = useMemo(() => [...dots].sort(byLabel).map((dot) => ({ dot, plain: withoutAccents(dot.label) })), [dots]);
  const found = useMemo(() => (isOpen ? matches(sorted, words) : []), [isOpen, sorted, words]);
  const shown = found.slice(0, MOST);
  const active = shown[at];
  const optionId = (place: number) => `${id}-${place}`;

  useEffect(() => {
    if (active) document.getElementById(optionId(at))?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const open = (next = words) => {
    setWords(next);
    setAt(0);
    setIsOpen(true);
  };

  const choose = (dot: Dot) => {
    setWords("");
    setIsOpen(false);
    onChoose(dot, field.current!);
  };

  const step = (by: number) => {
    if (!isOpen) open();
    else if (shown.length) setAt((at + by + shown.length) % shown.length);
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    const act = {
      ArrowDown: () => step(1),
      ArrowUp: () => step(-1),
      Enter: () => (active ? choose(active) : open()),
      Escape: () => (isOpen ? setIsOpen(false) : setWords("")),
    }[e.key];
    if (!act) return;
    e.preventDefault();
    act();
  };

  const none = `No dot has this in its name.${notShown ? ` ${notShown}` : ""}`;
  const more = found.length > MOST ? `The first ${MOST} of ${count(found.length, "dot")}. Type more of the name.` : null;

  return (
    <div className="graph-find">
      <input
        ref={field}
        className="base-field"
        role="combobox"
        aria-label="Find a dot"
        aria-expanded={isOpen}
        aria-controls={`${id}-list`}
        aria-autocomplete="list"
        aria-activedescendant={active && optionId(at)}
        autoComplete="off"
        spellCheck={false}
        placeholder="Find a dot"
        value={words}
        onChange={(e) => open(e.target.value)}
        onClick={() => !isOpen && open()}
        onBlur={() => setIsOpen(false)}
        onKeyDown={onKeyDown}
      />
      <p className="unseen" role="status">{isOpen && (found.length === 0 ? none : more ?? count(found.length, "dot"))}</p>
      <div className="graph-found base-panel" hidden={!isOpen} onMouseDown={(e) => e.preventDefault()}>
        <ul role="listbox" id={`${id}-list`} aria-label="Dots">
          {shown.map((dot, place) => (
            <li key={dot.id} id={optionId(place)} role="option" aria-selected={dot === active} onClick={() => choose(dot)}>
              <span className="graph-dot" style={{ background: dot.color }} aria-hidden="true" />
              <span dir="auto">{dot.label}</span>
              <span className="base-note base-quiet">{kindOf(dot)}</span>
            </li>
          ))}
        </ul>
        {(found.length === 0 || more) && <p className="base-note base-quiet" aria-hidden="true">{found.length === 0 ? none : more}</p>}
      </div>
    </div>
  );
}
