import { assert, clickButton, openTab, reloadPage, searchFor, waitForText } from "../helpers.mjs";
import { DRAWING, FACTS, FIELD, GRAPH, NONE, always, choose, fillsTheField, isShown, json, linked, note, openWith, outside, pause, settled, spotOf, zoomOf } from "../graph-page.mjs";
import { answerInstead, focused, indexHarbour } from "../harbour.mjs";

export const fresh = true;

const watchTheCanvas = (page) => page.evaluateOnNewDocument(() => {
  window.rings = [];
  window.names = [];
  const { stroke, fillText } = CanvasRenderingContext2D.prototype;
  CanvasRenderingContext2D.prototype.stroke = function (...path) {
    if (this.strokeStyle === "#e56936") window.rings.push(this.lineWidth);
    return stroke.apply(this, path);
  };
  CanvasRenderingContext2D.prototype.fillText = function (text, x, y) {
    const { a: zoom, e: right, f: down } = this.getTransform();
    const half = (this.measureText(text).width * zoom) / 2;
    window.names.push({ text, left: x * zoom + right - half, right: x * zoom + right + half, top: y * zoom + down, bottom: y * zoom + down + parseFloat(this.font) * zoom });
    return fillText.call(this, text, x, y);
  };
});

const oneFrame = (page) => page.evaluate(() => new Promise((done) => {
  requestAnimationFrame(() => {
    window.rings = [];
    window.names = [];
    requestAnimationFrame(() => requestAnimationFrame(() => done({ rings: window.rings, names: window.names })));
  });
}));

const middle = (page) => page.$eval(DRAWING, (el) => { const { left, top, width, height } = el.getBoundingClientRect(); return { x: left + width / 2, y: top + height / 2 }; });

async function farFromTheMiddle(page, id) {
  const [at, centre] = [await spotOf(page, id), await middle(page)];
  return Math.round(Math.hypot(at.x - centre.x, at.y - centre.y));
}

const movesTo = async (page, words) => {
  await page.click(FIELD, { count: 3 });
  await page.type(FIELD, words);
  return page.evaluate(async (field) => {
    const canvas = document.querySelector("canvas");
    const seen = new Set();
    document.querySelector(field).dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    for (let i = 0; i < 30; i++) {
      await new Promise(requestAnimationFrame);
      seen.add([canvas.__zoom.k.toFixed(2), Math.round(canvas.__zoom.x), Math.round(canvas.__zoom.y)].join(" "));
    }
    return [...seen];
  }, FIELD);
};

const many = (n) => Array.from({ length: n }, (_, i) => note(`n${i}`, `Note number ${i}`));

export const tests = {
  "a chosen dot has a thick ring, and nothing has one before": async ({ page }) => {
    await watchTheCanvas(page);
    await openWith(page);
    await page.waitForSelector("canvas");
    assert((await oneFrame(page)).rings.length === 0, "no ring before a choice");
    await choose(page, "quay");
    const { rings } = await oneFrame(page);
    assert(rings.length > 0 && rings.every((width) => width === 3), `one thick ring: ${rings}`);
  },

  "names in the drawing do not cover each other": async ({ page }) => {
    await watchTheCanvas(page);
    await openWith(page, { "/api/graph": always({ ...NONE, nodes: many(80), edges: many(80).map(({ id }, i) => ({ from: id, to: `n${i % 5}`, kind: "wikilink" })) }) });
    await page.waitForSelector("canvas");
    await settled(page);
    await choose(page, "Note number 7");
    await pause(600);
    const { names } = await oneFrame(page);
    const frame = names.slice(0, new Set(names.map(({ text }) => text)).size);
    const meet = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
    const pairs = frame.flatMap((a, i) => frame.slice(i + 1).filter((b) => meet(a, b)).map((b) => `${a.text} and ${b.text}`));
    assert(frame.length > 1 && pairs.length === 0, `${frame.length} names, these meet: ${pairs.slice(0, 5)}`);
  },

  "a long name in Arabic is cut at its end": async ({ page }) => {
    await watchTheCanvas(page);
    const title = "ملاحظات حول صيانة الرافعة في الميناء الشمالي";
    await openWith(page, { "/api/graph": always({ ...NONE, nodes: [note("crane", title)] }) });
    await choose(page, "ملاحظات");
    const { names } = await oneFrame(page);
    assert(names.length > 0 && /^\u2068ملاحظات.*…\u2069$/.test(names[0].text), `the name keeps its own direction: ${JSON.stringify(names[0])}`);
  },

  "the drawing follows a dot that is chosen while the dots still move": async ({ page }) => {
    await openWith(page, { "/api/graph": always({ ...GRAPH, nodes: [...GRAPH.nodes, ...many(60)] }) });
    await choose(page, "Note number 55");
    for (let i = 0; i < 6; i++) {
      await pause(300);
      const far = await farFromTheMiddle(page, "n55");
      assert(far < 40, `the dot is ${far} px from the middle`);
    }
  },

  "a person who moves the drawing takes it over": async ({ page }) => {
    await openWith(page, { "/api/graph": always({ ...GRAPH, nodes: [...GRAPH.nodes, ...many(60)] }) });
    await choose(page, "Note number 55");
    const { left, top } = await page.$eval(DRAWING, (el) => { const box = el.getBoundingClientRect(); return { left: box.left, top: box.top }; });
    await page.mouse.move(left + 12, top + 12);
    await page.mouse.down();
    await page.mouse.move(left + 312, top + 12, { steps: 5 });
    await page.mouse.up();
    await pause(400);
    const far = await farFromTheMiddle(page, "n55");
    assert(far > 100, `the drawing does not jump back: ${far} px from the middle`);
  },

  "at rest the drawing moves to the chosen dot, and it jumps when a person wants less motion": async ({ page }) => {
    await page.emulateMediaFeatures([{ name: "prefers-reduced-motion", value: "reduce" }]);
    await openWith(page);
    await page.waitForSelector("canvas");
    await pause(16_000);
    const jump = await movesTo(page, "quay");
    assert(jump.length <= 4, `it does not glide: ${jump.join(", ")}`);
    const far = await farFromTheMiddle(page, "quay");
    assert(far < 12, `the dot is ${far} px from the middle`);
    await page.emulateMediaFeatures([{ name: "prefers-reduced-motion", value: "no-preference" }]);
    const glide = await movesTo(page, "pilot");
    assert(glide.length > 4, `it glides: ${glide.join(", ")}`);
    await settled(page);
    const farAfter = await farFromTheMiddle(page, "pilot");
    assert(farAfter < 12, `the dot is ${farAfter} px from the middle`);
  },

  "a note with many links shows the first twelve, and the rest on request": async ({ page }) => {
    await openWith(page, { "/api/graph": always({ ...NONE, nodes: [note("hub", "Hub"), ...many(200)], edges: many(200).map(({ id }) => ({ from: "hub", to: id, kind: "wikilink" })) }) });
    await choose(page, "hub");
    assert((await linked(page, "Linked notes")).length === 12, "twelve at first");
    await clickButton(page, "Show the other 188");
    assert((await linked(page, "Linked notes")).length === 200, "then all");
    assert((await focused(page)) === "Note number 12", `the keyboard is on the first new one: ${await focused(page)}`);
  },

  "the facts of a note begin directly under its title": async ({ page }) => {
    await openWith(page);
    await choose(page, "pilot");
    await waitForText(page, "Investigating");
    const gap = await page.evaluate((s) => document.querySelector(`${s} .facts`).getBoundingClientRect().top - document.querySelector(`${s} > header`).getBoundingClientRect().bottom, FACTS);
    assert(Math.abs(gap - 16) < 1, `an empty place takes no room: ${gap}`);
  },

  "lessons and facts have shades of their own": async ({ page }) => {
    await openWith(page);
    await page.waitForSelector(FIELD);
    await page.type(FIELD, "memory");
    const shades = await page.$$eval("[role=option] .graph-dot", (all) => all.map((el) => getComputedStyle(el).backgroundColor));
    assert(shades.length === 2 && shades[0] !== shades[1], shades.join(" and "));
  },

  "while the page is hidden the drawing keeps its size and the place that a person chose": async ({ page }) => {
    await openWith(page);
    await page.waitForSelector("canvas");
    await settled(page);
    const centre = await middle(page);
    await page.mouse.move(centre.x, centre.y);
    await page.mouse.wheel({ deltaY: -600 });
    await settled(page);
    const size = () => page.$eval("canvas", (el) => `${el.width} by ${el.height}`);
    const was = await size();
    await openTab(page, "Memories");
    await pause(300);
    assert((await size()) === was, `hidden: ${await size()}, it was ${was}`);
    const before = await zoomOf(page);
    await openTab(page, "Graph");
    await pause(300);
    assert((await isShown(page, "canvas")) && JSON.stringify(await zoomOf(page)) === JSON.stringify(before), "the drawing is as it was left");
  },

  "the whole drawing is in view from the start, on a phone too, until a person moves it": async ({ page }) => {
    for (const width of [1400, 390]) {
      await page.setViewport({ width, height: 844 });
      await openWith(page);
      await page.waitForSelector("canvas");
      await pause(2500);
      assert((await outside(page)).length === 0, `${width} px: a dot is outside the drawing`);
      const centre = await middle(page);
      await page.mouse.move(centre.x, centre.y);
      await page.mouse.wheel({ deltaY: -600 });
      await pause(400);
      const near = await zoomOf(page);
      await pause(400);
      assert(JSON.stringify(await zoomOf(page)) === JSON.stringify(near), `${width} px: the drawing takes back what a person did`);
    }
  },

  "a person who leaves the graph while it still moves comes back to the whole drawing": async ({ page }) => {
    for (const width of [1400, 390]) {
      for (const stay of [100, 900]) {
        await page.setViewport({ width, height: 844 });
        await openWith(page);
        await page.waitForSelector("canvas");
        await pause(stay);
        await openTab(page, "Memories");
        await pause(1500);
        await openTab(page, "Graph");
        await settled(page);
        const lost = await outside(page);
        assert(lost.length === 0, `${width} px, left after ${stay} ms: outside the drawing are ${lost.join(", ")}`);
        assert(await fillsTheField(page), `${width} px, left after ${stay} ms: the drawing is a small spot in the field`);
      }
    }
  },

  "a graph that arrives while another page is open is drawn whole": async ({ page }) => {
    let letGo;
    const held = new Promise((resolve) => (letGo = resolve));
    await answerInstead(page, { "/api/graph": async () => { await held; return json(GRAPH); } });
    await page.reload({ waitUntil: "domcontentloaded" });
    await openTab(page, "Memories");
    letGo();
    await pause(1500);
    await openTab(page, "Graph");
    await page.waitForSelector("canvas");
    await settled(page);
    const lost = await outside(page);
    assert(lost.length === 0, `outside the drawing are ${lost.join(", ")}`);
    assert(await fillsTheField(page), "the drawing is a small spot in the field");
  },

  "what the last search found has a thin ring in the drawing": async ({ page, sandbox }) => {
    await indexHarbour(sandbox);
    await watchTheCanvas(page);
    await answerInstead(page, { "/api/graph": undefined, "/api/memories": undefined, "/api/document": undefined });
    await reloadPage(page);
    await searchFor(page, "read the tide tables on paper");
    await openTab(page, "Graph");
    await page.waitForSelector("[data-kind=found]");
    const found = parseInt(await page.$eval("[data-kind=found]", (el) => el.innerText), 10);
    const { rings } = await oneFrame(page);
    assert(rings.length > 0 && rings.length % found === 0 && rings.every((width) => width === 1.5), `${found} dots found, rings: ${rings}`);
  },
};
