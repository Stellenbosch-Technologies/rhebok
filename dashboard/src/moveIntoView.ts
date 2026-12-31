import type { FocusEvent } from "react";

export function moveIntoView(menu: HTMLElement | null, item: Element | null | undefined) {
  if (!menu || !item) return;
  const [room, place] = [menu.getBoundingClientRect(), item.getBoundingClientRect()];
  if (place.left < room.left) menu.scrollLeft -= room.left - place.left + 16;
  else if (place.right > room.right) menu.scrollLeft += place.right - room.right + 16;
}

export function followTheKeyboard(e: FocusEvent<HTMLElement>) {
  if (e.target.matches(":focus-visible")) moveIntoView(e.currentTarget, e.target);
}
