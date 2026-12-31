// Rhebok: the engraved plate in the light, and the same head and sun in light dots in the dark.
import { TOP, MIDDLE, FAR_LEFT, FAR_RIGHT, Y, LONG, LIGHT, DARK, above, arc, circle, dots, dotted, far, fig, line, round, svg, whole } from '../../lines/draw.mjs';
import { EDGE_MASKS } from './edge.mjs';

export default {
  name: 'rhebok',
  drawings: (figure) => {
    /**
     * Rhebok in the light: the engraved plate, with its net of lines drawn again so that they stay sharp where they leave it.
     * rise: how far the uprights run on above the plate. run: they run on to the edge of the cover, with nothing added.
     * edge: 'left' dissolves the left side into dots, 'top' fades the top out. left: how far the lines run to the left.
     */
    const plate = ({ rise = 0, edge = '', left = -300, run = false } = {}) => {
      const upright = [75.5, 215.5, 512.5, 563.5]; // measured in the plate, as is the sun: centre 315 308, radius 233
      const [u0, u1, u2, u3] = upright;
      const picture = figure('rhebok-plate.webp', 0, 0, 736, 901);
      const mask = { left: 'base-edge-left', top: 'base-edge-top-fade' }[edge];
      let over = '';
      if (run) over = line(`M${u0} 112V-1800M${u1} 44V-1800M${u2} 30V-1800M${u3} ${TOP}V-1800`, 't');
      else if (rise) {
        over = line(`M${u0} 112V${-rise + 60}M${u1} 44V${-rise}M${u3} ${TOP}V${-rise - 40}M${u0} ${-rise + 60}H${u1}M${u1} ${-rise}H1136M${u3} -20H1136`, 't')
          + dotted(`M${u1 + 14} ${-rise + 60}H${u3 - 8}`) + dots([[u1, -rise], [u3, -20]], 'n h')
          + dots([[u0, -rise + 60], [u3, -rise - 40]], 'q') + dots([[u3, -rise], [u1, -rise + 60]], 'n s');
      } else if (edge === 'top') over = line(`M${u3} ${TOP}V26`, 't') + dots([[u3, 26]], 'q');
      return `<g mask="url(#base-edge-ground)">${mask ? `<g mask="url(#${mask})">${picture}</g>` : picture}</g>${over && above(over)}`
        + line('M-90 324L118 121.3', 't') + line(`M${u3} ${TOP}H1200${left < 0 ? `M0 283.2H${left}M33 708.9H${left}` : ''}`, 't') + line(`M${u3} ${MIDDLE}H1200`, 'h')
        + dotted(arc(315, 308, 293.4, -29.5, 30)) + dots([[u3, TOP], [u3, MIDDLE], [707, MIDDLE]], 'n h') + dots([[u3, 462.5]], 'n s');
    };

    /** Rhebok in the dark: the same head and sun, drawn in light dots. */
    const head = ({ file = 'rhebok-antelope-light.svg', x = 60, y = 140, w = 620, top = -60, left = -400, foot = true, run = false } = {}) => {
      const h = w * 516 / 480;
      const [sx, sy, r] = [x + w * 222 / 480, y + w * 318 / 480, w * 205 / 480]; // the sun
      const [a, b, u, c] = [sx - r, sx + r, sy - r, sy - r - 100];
      return line(`M${left} ${round(sy)}H${round(a)}M${round(b)} ${round(sy)}H${FAR_RIGHT}M${round(a)} ${run ? -1800 : round(top + 70)}V1400M${round(b)} ${run ? -1800 : round(top)}V1400M${round(b)} ${round(u)}H${FAR_RIGHT}M${round(b)} ${round(top + 40)}H${FAR_RIGHT}${foot ? `M${left} ${round(sy + r)}H${FAR_RIGHT}` : ''}`)
        + line(`M${round(b)} ${round(u)}L${round(b - 100)} ${round(c)}H${round(a)}M${round(b)} ${round(sy + 90)}l1200 -900`)
        + dotted(circle(sx, sy, r + 34)) + dotted(`M${round(a)} ${round(top + 70)}H${round(b)}`) + figure(file, x, y, w, h)
        + dots([[b, u], [b, sy + 90], [a, sy]], 'n h') + dots([[a, top + 70], [b, top]], run ? 'n' : 'q') + dots([[b, sy], [b - 100, c], [a, c]])
        + dots([[b, sy + r], [b, top + 40], [a, sy + r]].filter((p) => foot || p[1] !== sy + r), 'n s');
    };

    return {
      // Without its figure the bar joins the cover below it, so no upright runs down into the lines of that picture.
      bar: (withFigure) => {
        const [w, x] = [76, -17];
        const [sx, r] = [x + w * 222 / 480, w * 205 / 480];
        const [a, b] = [round(sx - r), round(sx + r)];
        const net = withFigure ? 'M-214 -20V100M-94 -20V100M150 -20V100M232 34V100M150 14H1200M-94 34L-40 -20M150 34L204 88M-250 88L-214 52' : 'M-214 -20V52M-94 -20V52M150 -20V34M232 34V-20M150 14H1200M-94 34L-40 -20M150 34L204 -20';
        return far(line(net) + line(`M-214 52H${a}`) + dotted(`M-208 14H-98M${b + 6} 52H147`))
          + fig(figure('rhebok-antelope-small.svg', x, 0, w, w * 516 / 480, LIGHT) + figure('rhebok-antelope-small-light.svg', x, 0, w, w * 516 / 480, DARK))
          + (withFigure ? '' : `<g class="nofig">${line(`M${a} 52H${b}`)}${dots([[24, 34]], 'n s')}</g><g class="near">${line('M0 -20V52M0 34L54 -20M0 52H300')}${dotted('M-198 14H-6')}${dots([[0, 34]], 'n h')}${dots([[0, 52]], 'q')}</g>`)
          + dots([[-94, Y], [150, Y]], 'n h') + dots([[-214, 52]], 'q') + dots([[232, Y]]) + dots([[150, 14], [-94, 52]], 'n s');
      },
      side: () => svg(plate({ rise: 60 }), `base-art-side base-art-side-rhebok ${LIGHT}`) + svg(head(), `base-art-side base-art-side-rhebok ${DARK}`),
      empty: () => svg(head({ file: 'rhebok-antelope-ink.svg', y: 90, top: -110, left: FAR_LEFT }), `base-art-empty ${LIGHT}`) + svg(head({ y: 90, top: -110, left: FAR_LEFT }), `base-art-empty ${DARK}`),
      small: () => {
        const [w, sx, sy] = [78, -48, -27];
        const [x, y, h] = [sx - w * 222 / 480, sy - w * 318 / 480, w * 516 / 480];
        return line(`${LONG}M-100 -74V20M-100 -74H20M-14 -74V20`) + dotted(circle(sx, sy, 43)) + figure('rhebok-antelope-small.svg', x, y, w, h, LIGHT) + figure('rhebok-antelope-small-light.svg', x, y, w, h, DARK)
          + dots([[-100, -28], [-14, -74]], 'n h') + dots([[-100, -74]], 'q');
      },
      plain: () => line('M44 64V240M144 -40V240M-40 152H240M144 62H240M-20 150L44 64C58 44 74 30 98 30H124L144 62M44 98H144M144 98L214 40M94 30V98') + line('M144 98H240', 'h')
        + dotted(circle(94, 98, 44)) + dotted('M44 122H144') + dots([[124, 30], [144, 62], [144, 98]], 'n h') + dots([[44, 64]], 'q h') + dots([[44, 152]], 'q') + dots([[144, 152], [94, 98]]) + dots([[44, 98], [144, 122], [44, 122]], 'n s'),
      parts: { plate: whole(plate), head: whole(head) },
      defs: `<svg class="base-defs" aria-hidden="true"><defs>${EDGE_MASKS}</defs></svg>`,
    };
  },
};
