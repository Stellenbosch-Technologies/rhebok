import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { assert, clickButton, openStages, openTab, reloadPage, searchFor } from "../helpers.mjs";

export const fresh = true;

const AA_NORMAL_TEXT = 4.5;
const SRC = resolve(new URL(".", import.meta.url).pathname, "../../src");
const MUTED_TEXT_BACKGROUNDS = ["canvas", "page", "raised", "quiet", "soft"];
const CLASSES_UNDER_MUTED_TEXT = ["bg-ground", "bg-surface", "bg-sunken", "bg-accent-soft"];
const SMALLEST_TEXT = 14;
const SCHEMES = ["light", "dark"];
const FIELD_LOG_DAYS = 8;

async function indexMoreNotesThanAColumnShows(sandbox) {
  for (let day = 1; day <= FIELD_LOG_DAYS; day++) {
    writeFileSync(
      join(sandbox.corpus, `field-log-${day}.md`),
      `# Field log day ${day}\n\nThe beehive inspection on day ${day} found the queen laying and the honey frames filling.\n\n${day === 1 ? `## Weather\n\n${"The beehive stood in the sun all day. ".repeat(40)}\n` : ""}`,
    );
  }
  sandbox.indexed = true;
  sandbox.writeConfig();
  await sandbox.run("index");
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

async function inScheme(page, scheme) {
  await page.emulateMediaFeatures([{ name: "prefers-color-scheme", value: scheme }]);
}

function baseColors(page, names) {
  return page.evaluate((all) => {
    const probe = document.body.appendChild(document.createElement("i"));
    const read = (name) => {
      probe.style.color = "transparent";
      probe.style.color = `var(--base-${name})`;
      return getComputedStyle(probe).color.match(/[\d.]+/g).slice(0, 3).map(Number);
    };
    const colors = Object.fromEntries(all.map((name) => [name, read(name)]));
    probe.remove();
    return colors;
  }, names);
}

function wordsOnThePage(page) {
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

function failures(measured) {
  return measured
    .map((m) => ({ ...m, ratio: contrast(m.text, m.background) }))
    .filter((m) => m.ratio < AA_NORMAL_TEXT)
    .map((m) => `${m.label}: ${m.ratio.toFixed(2)}:1 (rgb ${m.text} on rgb ${m.background})`);
}

export const tests = {
  "muted text meets AA contrast on every background it sits on": async ({ page }) => {
    for (const scheme of SCHEMES) {
      await inScheme(page, scheme);
      const colors = await baseColors(page, ["text-quiet", ...MUTED_TEXT_BACKGROUNDS]);
      const short = MUTED_TEXT_BACKGROUNDS.flatMap((name) => {
        const ratio = contrast(colors["text-quiet"], colors[name]);
        return ratio < AA_NORMAL_TEXT ? [`muted on ${name}: ${ratio.toFixed(2)}:1`] : [];
      });
      assert(short.length === 0, `below ${AA_NORMAL_TEXT}:1 in ${scheme}:\n  ${short.join("\n  ")}`);
    }
  },

  "muted text can be read on the colours of the other pages too": async ({ page }) => {
    for (const scheme of SCHEMES) {
      await inScheme(page, scheme);
      const measured = await page.evaluate((classes) => classes.map((name) => {
        const el = document.body.appendChild(document.createElement("i"));
        el.className = `text-muted ${name}`;
        const { color, backgroundColor } = getComputedStyle(el);
        el.remove();
        const numbers = (value) => value.match(/[\d.]+/g).slice(0, 3).map(Number);
        return { label: name, text: numbers(color), background: numbers(backgroundColor) };
      }), CLASSES_UNDER_MUTED_TEXT);
      const short = failures(measured);
      assert(short.length === 0, `below ${AA_NORMAL_TEXT}:1 in ${scheme}:\n  ${short.join("\n  ")}`);
    }
  },

  "no muted text class carries an opacity modifier": async () => {
    const hits = sourceFiles(SRC).flatMap((file) =>
      readFileSync(file, "utf8")
        .split("\n")
        .flatMap((line, i) => (/\btext-muted\//.test(line) ? [`${file.slice(SRC.length + 1)}:${i + 1}`] : [])),
    );
    assert(hits.length === 0, `text-muted with an opacity modifier:\n  ${hits.join("\n  ")}`);
  },

  "every word on Search is large enough and can be read, in light and in dark": async ({ page, sandbox }) => {
    await indexMoreNotesThanAColumnShows(sandbox);
    const check = async (scheme, where) => {
      const words = await wordsOnThePage(page);
      assert(words.length > 10, `only ${words.length} words found on ${where}`);
      const small = words.filter((w) => w.size < SMALLEST_TEXT).map((w) => `${w.label}: ${w.size} px`);
      assert(small.length === 0, `under ${SMALLEST_TEXT} px on ${where}, in ${scheme}:\n  ${small.join("\n  ")}`);
      const short = failures(words);
      assert(short.length === 0, `below ${AA_NORMAL_TEXT}:1 on ${where}, in ${scheme}:\n  ${short.join("\n  ")}`);
    };
    for (const scheme of SCHEMES) {
      await inScheme(page, scheme);
      await reloadPage(page);
      await openTab(page, "Search");
      await check(scheme, "the first visit");
      await searchFor(page, "beehive inspection field log honey frames");
      await page.waitForSelector("[data-group=under] [data-hit]", { timeout: 5_000 });
      await check(scheme, "a search that sends nothing");
      await searchFor(page, "beehive inspection day found the queen laying and the honey frames filling");
      await clickButton(page, "Show more");
      await page.waitForSelector("[data-hit] dl", { timeout: 5_000 });
      await page.$eval(".hit-rows .hit-row", (el) => el.click());
      await page.waitForSelector(".hit-open dl", { timeout: 5_000 });
      await check(scheme, "the list");
      await openStages(page);
      await page.$eval("[data-testid=fused-column] .stage-name", (el) => el.click());
      await page.waitForSelector(".stage-open dl", { timeout: 5_000 });
      const counts = await page.$$eval("[data-testid$=-column] [data-count]", (all) => all.length);
      assert(counts === 5, `expected five column counts, found ${counts}`);
      const more = await page.$$eval("[data-testid$=-column] button.folded", (all) => all.map((b) => b.innerText));
      assert(more.some((t) => /^Show the other \d+$/.test(t)), `no column holds back notes; the question no longer exercises it: ${more}`);
      await check(scheme, "the five stages");
    }
  },

  "every word of the notices on Search can be read": async ({ page }) => {
    await page.setRequestInterception(true);
    let error;
    page.on("request", async (request) => {
      if (!request.url().includes("/api/search")) return request.continue();
      const answer = error ? { error } : { ...(await (await fetch(request.url())).json()), degraded: true, vectors_unavailable: "none yet", memory_unavailable: "too old" };
      return request.respond({ status: 200, contentType: "application/json", body: JSON.stringify(answer) });
    });
    for (const scheme of SCHEMES) {
      await inScheme(page, scheme);
      for (error of [undefined, "embedding model unavailable"]) {
        await reloadPage(page);
        await openTab(page, "Search");
        await page.type("input[aria-label='Search your knowledge base']", "beehive inspection day found the queen laying");
        await page.keyboard.press("Enter");
        await page.waitForSelector(".base-notice", { timeout: 5_000 });
        const words = await wordsOnThePage(page);
        const small = words.filter((w) => w.size < SMALLEST_TEXT).map((w) => `${w.label}: ${w.size} px`);
        const short = failures(words);
        assert(small.length + short.length === 0, `in ${scheme}, ${error ?? "with notices"}:\n  ${[...small, ...short].join("\n  ")}`);
      }
    }
  },
};
