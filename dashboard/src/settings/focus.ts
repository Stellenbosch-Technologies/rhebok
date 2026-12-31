import { useCallback, useEffect, useLayoutEffect, useRef, type RefObject } from "react";

type Find = () => HTMLElement | null | undefined;

export function useNextFocus(): (find: Find) => void {
  const next = useRef<Find | null>(null);
  useLayoutEffect(() => {
    const find = next.current;
    next.current = null;
    find?.()?.focus({ preventScroll: true });
  });
  return (find) => {
    next.current = find;
  };
}

export function useIsHere(): RefObject<boolean> {
  const isHere = useRef(true);
  useEffect(() => {
    isHere.current = true;
    return () => {
      isHere.current = false;
    };
  }, []);
  return isHere;
}

const LARGEST_SHARE = 0.6;

export function useRoomBelow(): (bar: HTMLElement | null) => void {
  const watcher = useRef<ResizeObserver | null>(null);
  return useCallback((bar) => {
    const { style } = document.documentElement;
    watcher.current?.disconnect();
    style.scrollPaddingBottom = "";
    if (!bar) return;
    watcher.current = new ResizeObserver(() => {
      const height = bar.offsetHeight;
      style.scrollPaddingBottom = height ? `${Math.round(Math.min(height + 16, window.innerHeight * LARGEST_SHARE))}px` : "";
    });
    watcher.current.observe(bar);
  }, []);
}
