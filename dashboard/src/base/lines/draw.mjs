// The strokes and dots that every drawing is made of. A path has one of these classes; css/covers.css gives it its colour and thickness:
//   l  thin line       t  thinner line     o  dotted line
//   n  round dot       q  square dot       s  smaller dot       h  a dot or line that stands out
export const round = (v) => Math.round(v * 10) / 10;
export const point = ([x, y]) => `${round(x)} ${round(y)}`;

export const line = (d, extra = '') => `<path class="l${extra && ` ${extra}`}" d="${d}"/>`;
export const dotted = (d) => `<path class="o" d="${d}"/>`;
export const dots = (points, kind = 'n') => `<path class="${kind}" d="${points.map((p) => `M${point(p)}h.01`).join('')}"/>`;

/** A point on a circle, at an angle in degrees, clockwise from three o'clock. */
export const onCircle = (cx, cy, r, angle) => [cx + r * Math.cos(angle * Math.PI / 180), cy + r * Math.sin(angle * Math.PI / 180)];
export const circle = (cx, cy, r) => `M${round(cx - r)} ${round(cy)}a${round(r)} ${round(r)} 0 1 1 ${round(2 * r)} 0a${round(r)} ${round(r)} 0 1 1 ${round(-2 * r)} 0`;
// In steps of at most 90 degrees: a nearly half-round arc in one piece drifts by a pixel when its ends are rounded.
export const arc = (cx, cy, r, from, to) => {
  const steps = Math.ceil((to - from) / 90);
  const end = (i) => point(onCircle(cx, cy, r, from + (to - from) * i / steps));
  return `M${end(0)}${Array.from({ length: steps }, (_, i) => `A${round(r)} ${round(r)} 0 0 1 ${end(i + 1)}`).join('')}`;
};
export const rays = (cx, cy, from, to, angles) => angles.map((a) => `M${point(onCircle(cx, cy, from, a))}L${point(onCircle(cx, cy, to, a))}`).join('');
/** Half the width of a circle at the height y. */
export const halfWidth = (cy, r, y) => Math.sqrt(Math.max(0, r * r - (y - cy) ** 2));
/** The five points of a star, from the top. */
export const FIVE = [-90, -18, 54, 126, 198];

export const svg = (inner, place = '', box = '0 0 736 901') => `<svg class="base-art${place && ` ${place}`}" viewBox="${box}" aria-hidden="true">${inner}</svg>`;
/** A large cover as a whole element. place: its own class, which says where it stands. The rest are the options of the drawing. */
export const whole = (make) => ({ place, box, ...options } = {}) => svg(make(options), place, box);
/** The figure of a bar. It is left out where the cover below the bar shows the figure already. */
export const fig = (inner) => `<g class="fig">${inner}</g>`;
/** What stands over the figure of a tall narrow cover. It is left out where there is no room for it. */
export const above = (inner) => `<g class="above">${inner}</g>`;
/** For a drawing that differs between light and dark: draw both, each with its class. */
export const LIGHT = 'base-light-only';
export const DARK = 'base-dark-only';

// A large cover is drawn in a box of 736 by 901. These three lines run from cover to cover, so covers side by side join up.
export const TOP = 152.2;
export const MIDDLE = 404.7;
export const LOW = 657.2;

// The long lines run past both edges of a panel, also of one as wide as a large screen. The panel cuts them off.
export const FAR_LEFT = -7000;
export const FAR_RIGHT = 7700;

// The bar on top of a page is 68 high, and its long line is in the middle.
export const Y = 34;
/** What is hidden where the room between the name and the menu is short. */
export const far = (inner) => `<g class="far">${inner}</g>`;

// The long line of a small cover. The lower right corner of that cover is at 0 0.
export const LONG = 'M-900 -28H0';
