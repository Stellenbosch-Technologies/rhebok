import { assert } from "./helpers.mjs";

export const AA_NORMAL_TEXT = 4.5;
export const SMALLEST_TEXT = 14;
export const SCHEMES = ["light", "dark"];
const WIDTHS = [320, 390, 768, 1000, 1400];
const WIDTHS_FOR_COLOURS = [390, 1400];
const SMALLEST_TARGET = 24;
const LOWEST_ROW_BUTTON = 28;
const US_DATE = /\b\d{1,2}\/\d{1,2}\/\d{4}\b/;

function luminance([r, g, b]) {
  const linear = (c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

export function contrast(a, b) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

export async function inScheme(page, scheme) {
  await page.emulateMediaFeatures([{ name: "prefers-color-scheme", value: scheme }]);
}

export function wordsOnThePage(page) {
  return page.evaluate(() => {
    const probe = document.createElement("canvas");
    probe.width = probe.height = 1;
    const ctx = probe.getContext("2d", { willReadFrequently: true });
    const paint = (...layers) => {
      ctx.clearRect(0, 0, 1, 1);
      for (const [fill, alpha] of layers) {
        ctx.globalAlpha = alpha;
        ctx.fillStyle = fill;
        ctx.fillRect(0, 0, 1, 1);
      }
      ctx.globalAlpha = 1;
      return [...ctx.getImageData(0, 0, 1, 1).data];
    };
    const above = (el) => {
      const nodes = [];
      for (let node = el; node; node = node.parentElement) nodes.push(node);
      return nodes;
    };
    const backgroundBehind = (el) => {
      const fills = above(el).map((node) => getComputedStyle(node).backgroundColor);
      const solid = fills.findIndex((fill) => paint([fill, 1])[3] === 255);
      return fills.slice(0, solid < 0 ? undefined : solid + 1).reverse().map((fill) => [fill, 1]);
    };
    const opacityOf = (el) => above(el).reduce((product, node) => product * Number(getComputedStyle(node).opacity), 1);
    const words = [];
    const texts = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    while (texts.nextNode()) {
      const text = texts.currentNode.textContent.trim();
      const el = texts.currentNode.parentElement;
      if (!/[\p{L}\p{N}]/u.test(text) || !el.checkVisibility() || el.closest("option, svg, style, script")) continue;
      const layers = backgroundBehind(el);
      const style = getComputedStyle(el);
      words.push({
        label: `"${text.slice(0, 40)}"`,
        whole: text,
        size: parseFloat(style.fontSize),
        text: paint(...layers, [style.color, opacityOf(el)]).slice(0, 3),
        background: paint(...layers).slice(0, 3),
      });
    }
    for (const el of document.querySelectorAll("input, select, textarea")) {
      if (!el.checkVisibility()) continue;
      const layers = backgroundBehind(el);
      const style = getComputedStyle(el);
      words.push({ label: `the field "${el.getAttribute("aria-label")}"`, size: parseFloat(style.fontSize), text: paint(...layers, [style.color, 1]).slice(0, 3), background: paint(...layers).slice(0, 3) });
    }
    return words;
  });
}

export function failures(measured) {
  return measured
    .map((m) => ({ ...m, ratio: contrast(m.text, m.background) }))
    .filter((m) => m.ratio < AA_NORMAL_TEXT)
    .map((m) => `${m.label}: ${m.ratio.toFixed(2)}:1 (rgb ${m.text} on rgb ${m.background})`);
}

function faultsOfThePage(page) {
  return page.evaluate((least, lowest) => {
    const faults = [];
    const main = document.querySelector("main");
    const shown = (el) => el.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true });
    const wider = document.documentElement.scrollWidth - document.documentElement.clientWidth;
    if (wider > 0) {
      const out = [...document.querySelectorAll("body *")].filter((el) => shown(el) && el.getBoundingClientRect().right > document.documentElement.clientWidth + 1);
      faults.push(`the page is ${wider} px wider than the window, first at <${out.at(-1)?.tagName.toLowerCase()} class="${out.at(-1)?.className}">`);
    }
    const titles = [...document.querySelectorAll("h1")].filter(shown);
    if (titles.length !== 1) faults.push(`${titles.length} page titles: ${titles.map((el) => el.innerText).join(" | ")}`);
    const levels = [...main.querySelectorAll("h1, h2, h3, h4")].filter(shown).map((el) => [Number(el.tagName[1]), el.innerText]);
    levels.forEach(([level, text], i) => {
      if (i > 0 && level > levels[i - 1][0] + 1) faults.push(`a heading of level ${level} follows one of level ${levels[i - 1][0]}: ${text}`);
    });
    const texts = document.createTreeWalker(main, NodeFilter.SHOW_TEXT);
    while (texts.nextNode()) {
      const el = texts.currentNode.parentElement;
      const text = texts.currentNode.textContent.trim();
      if (!text || !shown(el) || el.closest("svg, script, style, option")) continue;
      const style = getComputedStyle(el);
      if (style.textTransform === "uppercase") faults.push(`in capitals: "${text.slice(0, 40)}"`);
      if (parseFloat(style.letterSpacing) > 0.2) faults.push(`letters stand apart: "${text.slice(0, 40)}"`);
      if (style.textOverflow === "ellipsis" && el.scrollWidth > el.clientWidth + 1) faults.push(`cut off: "${text.slice(0, 60)}"`);
    }
    for (const el of main.querySelectorAll("button, a[href], input, select, textarea, summary, [role=switch], [role=radio]")) {
      if (!shown(el)) continue;
      const { width, height } = el.getBoundingClientRect();
      const name = el.getAttribute("aria-label") ?? (el.labels?.length ? el.labels[0].innerText : el.innerText) ?? "";
      const about = `<${el.tagName.toLowerCase()}> "${(name || el.outerHTML).slice(0, 60)}"`;
      if (!name.trim()) faults.push(`has no name: ${about}`);
      const inASentence = getComputedStyle(el).display === "inline";
      const label = el.closest("label");
      const place = ["checkbox", "radio"].includes(el.type) && label ? label.getBoundingClientRect() : { width, height };
      if (place.width < least || place.height < least) faults.push(`${Math.round(place.width)} by ${Math.round(place.height)} px is too small to press: ${about}`);
      else if (el.tagName === "BUTTON" && !inASentence && place.height < lowest) faults.push(`${Math.round(place.height)} px is too low to press: ${about}`);
    }
    return [...new Set(faults)];
  }, SMALLEST_TARGET, LOWEST_ROW_BUTTON);
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 120));

export async function assertPlain(page, where, { widths = WIDTHS } = {}) {
  const { width: before, height } = page.viewport();
  const faults = new Map();
  const widthsForColours = widths.some((width) => WIDTHS_FOR_COLOURS.includes(width)) ? WIDTHS_FOR_COLOURS : widths.slice(-1);
  const add = (fault, at) => faults.set(fault, [...(faults.get(fault) ?? []), at]);
  for (const width of widths) {
    await page.setViewport({ width, height });
    await settle();
    for (const fault of await faultsOfThePage(page)) add(fault, `${width} px`);
    if (!widthsForColours.includes(width)) continue;
    for (const scheme of SCHEMES) {
      await inScheme(page, scheme);
      const words = await wordsOnThePage(page);
      for (const word of words) {
        if (word.size < SMALLEST_TEXT) add(`only ${word.size} px: ${word.label}`, `${width} px`);
        if (US_DATE.test(word.whole ?? word.label)) add(`a date as in the United States: ${word.label}`, `${width} px`);
      }
      for (const fault of failures(words)) add(fault, `${width} px, ${scheme}`);
    }
    await inScheme(page, "light");
  }
  await page.setViewport({ width: before, height });
  await settle();
  assert(faults.size === 0, `${where}, ${faults.size} faults:\n  ${[...faults].map(([fault, at]) => `${fault} (${[...new Set(at)].join("; ")})`).join("\n  ")}`);
}
