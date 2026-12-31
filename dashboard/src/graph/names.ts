import { PALETTE } from "../api";
import type { Dot } from "./dots";
import { nameInDrawing } from "./words";

type Box = { left: number; right: number; top: number; bottom: number };

const NODE_VALUE = 4;
const LABEL_CHARS = 32;
const SMALLEST_TEXT_REM = 0.875;
const HEART = 0.6;

export const NODE_REL_SIZE = 4;
const LABEL_ZOOM = 1;

export const nodeValue = (dot: { inbound?: number }) => NODE_VALUE + 2 * Math.sqrt(dot.inbound ?? 0);
export const nodeRadius = (dot: { inbound?: number }) => Math.sqrt(nodeValue(dot)) * NODE_REL_SIZE;
const FIRST_STRONG = "\u2068";
const END_OF_DIRECTION = "\u2069";
const shortTitle = (t: string) => (t.length > LABEL_CHARS ? `${FIRST_STRONG}${t.slice(0, LABEL_CHARS - 1).trimEnd()}…${END_OF_DIRECTION}` : t);

const meet = (a: Box, b: Box): boolean => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;

const textSize = (): number => SMALLEST_TEXT_REM * parseFloat(getComputedStyle(document.documentElement).fontSize);

const isIn = (room: Box, { x = NaN, y = NaN }: Dot): boolean => x > room.left && x < room.right && y > room.top && y < room.bottom;

const heartOf = (dot: Dot): Box => {
  const [x, y, r] = [dot.x!, dot.y!, nodeRadius(dot) * HEART];
  return { left: x - r, right: x + r, top: y - r, bottom: y + r };
};

export function drawNames(ctx: CanvasRenderingContext2D, zoom: number, room: Box, dots: Dot[], isAlwaysNamed: (dot: Dot) => boolean) {
  const size = textSize() / zoom;
  const gap = 3 / zoom;
  const near = dots.filter((dot) => isIn(room, dot));
  const hearts = near.map(heartOf);
  const named: Box[] = [];
  ctx.font = `${size}px "IBM Plex Sans", sans-serif`;
  ctx.textAlign = "center";
  ctx.textBaseline = "top";
  ctx.lineJoin = "round";
  ctx.lineWidth = 4 / zoom;
  ctx.strokeStyle = PALETTE.viewport;
  ctx.fillStyle = PALETTE.viewportText;
  for (const dot of near) {
    const isWanted = isAlwaysNamed(dot);
    if (zoom < LABEL_ZOOM && !isWanted) continue;
    const { x, y } = dot as Required<Dot>;
    const name = shortTitle(nameInDrawing(dot));
    const half = ctx.measureText(name).width / 2 + gap;
    const top = y + nodeRadius(dot) + gap;
    const place = { left: x - half, right: x + half, top, bottom: top + size + gap };
    if (named.some((box) => meet(box, place)) || (!isWanted && hearts.some((box) => meet(box, place)))) continue;
    named.push(place);
    ctx.strokeText(name, x, top);
    ctx.fillText(name, x, top);
  }
}
