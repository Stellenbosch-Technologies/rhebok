/*! @stelltec/base 0.1.1 */
// The drawings in lines and dots, as strings of SVG. No packages, and it runs in Node and in a browser.
//
//   import { drawings } from './base/lines/lines.mjs';
//   import mine from './base/products/<name>/drawings.mjs';
//   const draw = drawings([mine], (file) => `/figures/${file}`);   // where the product serves the files of products/<name>/figures/
//   draw.side('<name>');
import { round, svg } from './draw.mjs';

export const drawings = (products, href = (file, name) => `products/${name}/figures/${file}`) => {
  const sets = new Map(products.map(({ name, drawings: make }) => {
    const at = (file) => {
      const address = href(file, name);
      if (!address) throw new Error(`There is no address for ${file} of ${name}`);
      return String(address).replaceAll('&', '&amp;').replaceAll('"', '&quot;');
    };
    const figure = (file, x, y, w, h, extra = '') => `<image${extra ? ` class="${extra}"` : ''} href="${at(file)}" x="${round(x)}" y="${round(y)}" width="${round(w)}" height="${round(h)}"/>`;
    return [name, make(figure, at)];
  }));
  const one = (kind) => (name, ...rest) => {
    const make = sets.get(name)?.[kind];
    if (!make) throw new Error(`There is no drawing "${kind}" of ${name}`);
    return make(...rest);
  };
  return {
    /** The lines between the name and the menu. Stretches with its place. figure: false, where the cover below shows the figure. */
    bar: (name, { figure: withFigure = true } = {}) => `<span class="base-lines base-lines-${name}${withFigure ? '' : ' base-lines-bare'}" aria-hidden="true"><i></i><span><svg class="base-art" viewBox="-320.5 -.5 640 68">${one('bar')(name, withFigure)}</svg></span></span>`,
    /** The cover beside a menu: the figure stands at the foot, and its lines run on above and beside it. */
    side: one('side'),
    /** A first or empty screen, in ink on the page. */
    empty: one('empty'),
    /** A small cover, 200 by 120. */
    small: (name) => svg(one('small')(name), 'base-art-small', '-200 -120 200 120'),
    /** The lines and dots of a product without its figure, 200 by 200. */
    plain: (name) => svg(one('plain')(name), 'base-art-plain', '0 0 200 200'),
    /** What else a product draws, as a whole element: part('<name>', 'star', { place: 'my-star' }). place is a class of your own. */
    part: (name, part, ...rest) => {
      const make = sets.get(name)?.parts[part];
      if (!make) throw new Error(`There is no drawing "${part}" of ${name}`);
      return make(...rest);
    },
    /** The masks that some covers need. Put them on the page once. */
    defs: [...sets.values()].map((set) => set.defs ?? '').join(''),
  };
};
