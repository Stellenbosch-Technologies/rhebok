import { useLayoutEffect, useRef } from "react";
import { count } from "../components";
import { followTheKeyboard } from "../moveIntoView";
import { SECTIONS, type Section } from "./model";

type Props = { current: Section; problemsIn: (s: Section) => number; changesIn: (s: Section) => number; onOpen: (s: Section) => void };

function Sign({ is, words }: { is: string; words: string }) {
  return <span className="settings-sign" data-status={is} title={words}><span className="base-icon" aria-hidden="true" /><span className="unseen">, {words}</span></span>;
}

export function SectionList({ current, problemsIn, changesIn, onOpen }: Props) {
  const list = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const item = list.current?.querySelector<HTMLElement>("[aria-current]");
    if (!list.current || !item) return;
    const { left, right } = item.getBoundingClientRect();
    const room = list.current.getBoundingClientRect();
    if (left < room.left || right > room.right) list.current.scrollLeft += left - room.left - (room.width - item.offsetWidth) / 2;
  }, [current]);
  return (
    <nav className="base-tabs settings-sections" aria-label="Sections of the settings" ref={list} onFocus={followTheKeyboard}>
      {SECTIONS.map((section) => {
        const [problems, changes] = [problemsIn(section), changesIn(section)];
        return (
          <button key={section} type="button" aria-current={section === current ? "page" : undefined} onClick={() => onOpen(section)}>
            {section}
            {problems > 0 && <Sign is="blocked" words={count(problems, "problem")} />}
            {changes > 0 && <Sign is="draft" words={count(changes, "unsaved change")} />}
          </button>
        );
      })}
    </nav>
  );
}
