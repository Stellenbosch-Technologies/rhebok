import { useEffect, useLayoutEffect, useRef } from "react";
import { draw, inside } from "./drawings";
import { followTheKeyboard, moveIntoView } from "./moveIntoView";

const SIDE = { __html: draw.defs + draw.side("rhebok") };
const BAR = { __html: inside(draw.bar("rhebok")) };

export function Cover<Name extends string>({ tabs, current, onOpen }: { tabs: readonly Name[]; current: Name | null; onOpen: (tab: Name) => void }) {
  const cover = useRef<HTMLElement>(null);
  const menu = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const measure = () => cover.current?.style.setProperty("--above-menu", `${menu.current?.offsetTop ?? 0}px`);
    const resized = new ResizeObserver(measure);
    if (cover.current) resized.observe(cover.current);
    return () => resized.disconnect();
  }, []);
  useEffect(() => moveIntoView(menu.current, menu.current?.querySelector("[aria-current]")), [current]);
  return (
    <header className="base-side" ref={cover}>
      <div className="base-side-art" aria-hidden="true" dangerouslySetInnerHTML={SIDE} />
      <span className="base-lines base-lines-rhebok" aria-hidden="true" dangerouslySetInnerHTML={BAR} />
      <div className="base-name">Rhebok</div>
      <nav className="base-menu" aria-label="Dashboard" ref={menu} onFocus={followTheKeyboard}>
        {tabs.map((tab) => (
          <button key={tab} type="button" className="base-item" aria-current={tab === current ? "page" : undefined} onClick={() => onOpen(tab)}>
            {tab}
          </button>
        ))}
      </nav>
    </header>
  );
}
