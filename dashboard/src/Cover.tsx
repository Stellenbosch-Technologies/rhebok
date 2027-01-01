import { useEffect, useLayoutEffect, useRef, type FocusEvent } from "react";
import { draw, inside } from "./drawings";

const SIDE = { __html: draw.defs + draw.side("rhebok") };
const BAR = { __html: inside(draw.bar("rhebok")) };

function moveIntoView(menu: HTMLElement | null, item: Element | null | undefined) {
  if (!menu || !item) return;
  const [room, place] = [menu.getBoundingClientRect(), item.getBoundingClientRect()];
  if (place.left < room.left) menu.scrollLeft -= room.left - place.left + 16;
  else if (place.right > room.right) menu.scrollLeft += place.right - room.right + 16;
}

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
      <nav className="base-menu" aria-label="Dashboard" ref={menu} onFocus={(e: FocusEvent) => e.target.matches(":focus-visible") && moveIntoView(menu.current, e.target)}>
        {tabs.map((tab) => (
          <button key={tab} type="button" className="base-item" aria-current={tab === current ? "page" : undefined} onClick={() => onOpen(tab)}>
            {tab}
          </button>
        ))}
      </nav>
    </header>
  );
}
