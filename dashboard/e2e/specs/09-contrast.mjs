import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { assert, openTab, reloadPage, waitForText } from "../helpers.mjs";

export const fresh = true;

const AA_NORMAL_TEXT = 4.5;
const SRC = resolve(new URL(".", import.meta.url).pathname, "../../src");
const MUTED_TEXT_BACKGROUNDS = ["ground", "surface", "sunken", "accent-soft"];
const FIELD_LOG_DAYS = 8;

async function indexMoreNotesThanAColumnShows(sandbox) {
  for (let day = 1; day <= FIELD_LOG_DAYS; day++) {
    writeFileSync(
      join(sandbox.corpus, `field-log-${day}.md`),
      `# Field log day ${day}\n\nThe beehive inspection on day ${day} found the queen laying and the honey frames filling.\n`,
    );
  }
  sandbox.indexed = true;
  sandbox.writeConfig();
  await sandbox.run("index");
}

function themeColors() {
  const css = readFileSync(join(SRC, "theme.css"), "utf8");
  return Object.fromEntries([...css.matchAll(/--color-([a-z-]+):\s*#([0-9a-f]{6})\s*;/gi)].map(([, name, hex]) => [name, hex]));
}

function channels(hex) {
  return [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16));
}

function luminance([r, g, b]) {
  const linear = (c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

function contrast(a, b) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

function sourceFiles(dir) {
  return readdirSync(dir, { recursive: true })
    .map(String)
    .filter((f) => /\.(tsx?|css)$/.test(f))
    .map((f) => join(dir, f));
}

async function searchColumnLabels(page) {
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
    const backgroundBehind = (el) => {
      for (let node = el; node; node = node.parentElement) {
        const fill = getComputedStyle(node).backgroundColor;
        if (paint([fill, 1])[3] === 255) return fill;
      }
      return "#ffffff";
    };
    const opacityOf = (el) => {
      let product = 1;
      for (let node = el; node; node = node.parentElement) product *= Number(getComputedStyle(node).opacity);
      return product;
    };
    const measure = (label, el) => {
      const background = backgroundBehind(el);
      return {
        label,
        text: paint([background, 1], [getComputedStyle(el).color, opacityOf(el)]).slice(0, 3),
        background: paint([background, 1]).slice(0, 3),
      };
    };
    const names = ["vector", "bm25", "graph", "fused · weighted", "injected"];
    const counts = [...document.querySelectorAll("span")]
      .filter((s) => names.includes(s.textContent) && s.nextElementSibling)
      .map((s) => measure(`${s.textContent} count`, s.nextElementSibling));
    const overflow = [...document.querySelectorAll("div")]
      .filter((d) => /^\+ \d+ more$/.test(d.textContent.trim()))
      .map((d) => measure(`"${d.textContent.trim()}"`, d));
    return { counts, overflow };
  });
}

function failures(measured) {
  return measured
    .map((m) => ({ ...m, ratio: contrast(m.text, m.background) }))
    .filter((m) => m.ratio < AA_NORMAL_TEXT)
    .map((m) => `${m.label}: ${m.ratio.toFixed(2)}:1 (rgb ${m.text} on rgb ${m.background})`);
}

export const tests = {
  "muted text meets AA contrast on every background it sits on": async () => {
    const colors = themeColors();
    const muted = colors.muted;
    assert(muted, "theme.css defines no --color-muted");
    const short = MUTED_TEXT_BACKGROUNDS.flatMap((name) => {
      assert(colors[name], `theme.css defines no --color-${name}`);
      const ratio = contrast(channels(muted), channels(colors[name]));
      return ratio < AA_NORMAL_TEXT ? [`muted on ${name}: ${ratio.toFixed(2)}:1`] : [];
    });
    assert(short.length === 0, `below ${AA_NORMAL_TEXT}:1:\n  ${short.join("\n  ")}`);
  },

  "no muted text class carries an opacity modifier": async () => {
    const hits = sourceFiles(SRC).flatMap((file) =>
      readFileSync(file, "utf8")
        .split("\n")
        .flatMap((line, i) => (/\btext-muted\//.test(line) ? [`${file.slice(SRC.length + 1)}:${i + 1}`] : [])),
    );
    assert(hits.length === 0, `text-muted with an opacity modifier:\n  ${hits.join("\n  ")}`);
  },

  "search column counts and their overflow line are readable": async ({ page, sandbox }) => {
    await indexMoreNotesThanAColumnShows(sandbox);
    await reloadPage(page);
    await openTab(page, "Search");
    const input = await page.waitForSelector("input");
    await input.type("beehive inspection field log honey frames");
    await page.keyboard.press("Enter");
    await waitForText(page, "INJECTED");
    const { counts, overflow } = await searchColumnLabels(page);
    assert(counts.length === 5, `expected five column counts, found ${counts.map((c) => c.label).join(", ")}`);
    assert(overflow.length > 0, "no column overflowed into a \"+ N more\" line; the query no longer exercises it");
    const short = failures([...counts, ...overflow]);
    assert(short.length === 0, `below ${AA_NORMAL_TEXT}:1:\n  ${short.join("\n  ")}`);
  },
};
