import { useEffect, type RefObject } from "react";

const TITLE = "h1, h2, h3";
const AROUND = "li, [data-group], .part, section, .tab";

function boxesAround(el: HTMLElement): HTMLElement[] {
  const box = el.closest<HTMLElement>(AROUND);
  return box?.parentElement ? [box, ...boxesAround(box.parentElement)] : [];
}

export function useFocusThatStays(place: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const page = place.current;
    if (!page) return;
    let last: HTMLElement | null = null;
    let around: HTMLElement[] = [];
    const remember = ({ target }: FocusEvent) => {
      last = target as HTMLElement;
      around = boxesAround(last);
    };
    const whatFollows = () => {
      const name = last?.closest<HTMLElement>("[data-returns]")?.dataset.returns;
      const same = name && page.querySelector<HTMLElement>(`[data-returns="${name}"] button`);
      if (same) return same;
      const title = around.map((box) => (box.isConnected ? box.querySelector<HTMLElement>(TITLE) : null)).find(Boolean);
      if (title) title.tabIndex = -1;
      return title;
    };
    const keep = () => {
      if (!last || last.isConnected || document.activeElement !== document.body) return;
      whatFollows()?.focus({ preventScroll: true });
    };
    page.addEventListener("focusin", remember);
    const watch = new MutationObserver(keep);
    watch.observe(page, { childList: true, subtree: true });
    return () => {
      page.removeEventListener("focusin", remember);
      watch.disconnect();
    };
  }, []);
}
