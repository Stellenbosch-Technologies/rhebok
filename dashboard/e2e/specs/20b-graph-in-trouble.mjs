import { assert, clickButton, openTab, reloadPage, waitForText } from "../helpers.mjs";
import { FACTS, FIELD, DRAWING, NONE, note, memory, MEMORIES, GRAPH, DOCUMENT, json, always, openWith, facts, described, options, pause, choose, linked, settled, spotOf } from "../graph-page.mjs";
import { answerInstead, focused } from "../harbour.mjs";
import { assertPlain } from "../measure.mjs";

export const fresh = true;
export const allowErrors = [/status of 500/, /status of 503/];

async function assertFitsLargeText(page, where) {
  await page.setViewport({ width: 320, height: 640 });
  await page.evaluate(() => { document.documentElement.style.fontSize = "32px"; });
  await pause(200);
  const out = await page.evaluate(() => {
    const edge = document.documentElement.clientWidth;
    const all = [...document.querySelectorAll("main :is(button, input, select, label, span, p, h1, h2, h3, dd, li)")];
    const wider = document.documentElement.scrollWidth - edge;
    return [...(wider > 0 ? [`${wider} px wider`] : []), ...all.filter((el) => el.checkVisibility() && !el.closest(".unseen") && el.getBoundingClientRect().right > edge).map((el) => el.outerHTML.slice(0, 80))];
  });
  assert(out.length === 0, `${where}, at 200 % text, goes out of the window: ${out.join(" | ")}`);
}

const LONG = "Supercalifragilistic".repeat(10);

export const tests = {
  "the first reading of the graph says that it is busy, in a place that is read aloud": async ({ page }) => {
    let answer;
    await openWith(page);
    await answerInstead(page, { "/api/graph": () => new Promise((resolve) => { answer = () => resolve(json(GRAPH)); }) });
    await page.reload({ waitUntil: "domcontentloaded" });
    await waitForText(page, "Loading…");
    assert(await page.$$eval(".graph [role=status]", (all) => all.some((el) => el.innerText === "Loading…")), "a screen reader hears it");
    await assertPlain(page, "a graph that is not there yet");
    answer();
    await page.waitForSelector("canvas");
    assert(!(await page.$eval(".graph", (el) => el.innerText)).includes("Loading…"), "and it goes away");
  },

  "a slow answer to a new number says that rhebok still reads, and an old answer never wins": async ({ page }) => {
    const waiting = {};
    await openWith(page);
    await page.waitForSelector("canvas");
    await answerInstead(page, { "/api/graph": (_, request) => new Promise((resolve) => { waiting[new URL(request.url()).searchParams.get("min_docs")] = (names) => resolve(json({ ...GRAPH, entities: GRAPH.entities.slice(0, names) })); }) });
    await page.select("[data-testid=min-docs]", "5");
    await waitForText(page, "Reading the graph again…");
    assert(await page.$$eval(".graph [role=status]", (all) => all.some((el) => el.innerText === "Reading the graph again…")), "a screen reader hears it");
    await assertPlain(page, "a graph that is read again");
    await page.select("[data-testid=min-docs]", "3");
    for (let i = 0; i < 50 && !waiting[3]; i++) await pause(100);
    waiting[3](1);
    await page.waitForFunction(() => !document.querySelector(".graph").innerText.includes("Reading the graph again…"));
    waiting[5](0);
    await page.waitForNetworkIdle({ idleTime: 300 });
    assert((await page.$eval("[data-testid=entity-controls]", (el) => el.innerText)).includes("Names (1)"), "the answer to the last question stands");
  },

  "a drawing without a dot says why it is empty": async ({ page }) => {
    await openWith(page, { "/api/graph": always({ ...NONE, nodes: GRAPH.nodes.filter((n) => n.source_type === "transcript") }) });
    await waitForText(page, "There is nothing to draw. Not shown now: past sessions.");
    assert((await described(page)) === "A drawing without dots. Not shown now: past sessions.", await described(page));
    await assertPlain(page, "a drawing without dots");
    await page.click("[data-testid=toggle-sessions]");
    assert(!(await page.$eval(".graph", (el) => el.innerText)).includes("nothing to draw") && /2 past sessions/.test(await described(page)), await described(page));
  },

  "each suggestion has an id that a screen reader can follow": async ({ page }) => {
    await openWith(page, { "/api/graph": always({ ...GRAPH, entities: [{ id: "entity:graham kendall", name: "Graham Kendall", kind: "person", docs: 2 }] }) });
    await page.waitForSelector(FIELD);
    await page.type(FIELD, "kendall");
    const id = await page.$eval(FIELD, (el) => el.getAttribute("aria-activedescendant"));
    assert(id && !/\s/.test(id) && (await page.evaluate((x) => document.getElementById(x)?.getAttribute("role"), id)) === "option", `an id has no spaces: ${id}`);
  },

  "the field finds a name without its accents, and with them in either form": async ({ page }) => {
    await openWith(page, { "/api/graph": always({ ...NONE, nodes: [note("cafe", "The Cafe\u0301 by the quay"), note("crane", "ملاحظات الرافعة"), note("other", "Pontoon")] }) });
    await page.waitForSelector(FIELD);
    for (const words of ["cafe", "caf\u00e9", "CAFE\u0301"]) {
      await page.click(FIELD, { count: 3 });
      await page.type(FIELD, words);
      assert((await options(page)).length === 1, `“${words}” finds one dot: ${await options(page)}`);
    }
    await choose(page, "الرافعة");
    assert((await facts(page)).startsWith("ملاحظات الرافعة Note"), await facts(page));
  },

  "a name of an unknown kind is only a name": async ({ page }) => {
    await openWith(page, { "/api/graph": always({ ...GRAPH, entities: [{ id: "entity:kendall", name: "Kendall", kind: "name", docs: 2 }] }) });
    await choose(page, "kendall");
    assert((await facts(page)).startsWith("Kendall Name Notes with this name"), await facts(page));
    assert(!(await facts(page)).includes("Name, name"), await facts(page));
  },

  "a dot that is gone says nothing false about its links": async ({ page }) => {
    let graph = GRAPH;
    await openWith(page, { "/api/graph": async () => json(graph) });
    await choose(page, "kendall");
    graph = { ...GRAPH, entities: [], entities_total: 0, entities_shown: 0, edges: GRAPH.edges.filter((e) => e.kind !== "mentions") };
    await page.select("[data-testid=min-docs]", "5");
    await waitForText(page, "This dot is not in the graph any more.");
    assert(!(await facts(page)).includes("No note has this name"), `two notes have it, so the page cannot say this: ${await facts(page)}`);
    await clickButton(page, "Close the facts of this dot");
    assert((await focused(page)) === "Find a dot", await focused(page));
  },

  "a note that fits with two passages stands in the list once": async ({ page }) => {
    const passage = (relevance) => ({ doc_id: "pilot", title: "Pilot boat", uri: "a", relevance });
    await openWith(page, { "/api/memory/reach": always({ reach: [passage(0.61), { doc_id: "tides", title: "Tide tables", uri: "b", relevance: 0.6 }, passage(0.72)] }) });
    await choose(page, "memory one");
    await clickButton(page, "Show the notes that fit this memory");
    await waitForText(page, "Relevance");
    assert((await linked(page, "Notes that fit this memory")).join("; ") === "Pilot boat | Relevance 0.720; Tide tables | Relevance 0.600", (await linked(page, "Notes that fit this memory")).join("; "));
  },

  "facts that could not be read can be asked for again, and the keyboard stays in them": async ({ page }) => {
    let answer = json(null, 503);
    let memories = json(null, 503);
    await openWith(page, { "/api/document": async () => answer, "/api/memories": async () => memories });
    await choose(page, "pilot");
    await waitForText(page, "The index is busy");
    assert(await page.$$eval(`${FACTS} [role=status]`, (all) => all.some((el) => el.innerText.includes("The index is busy"))), "a screen reader hears why");
    await assertPlain(page, "facts that could not be read");
    answer = json(DOCUMENT);
    await page.focus(`${FACTS} [role=status] button`);
    await page.keyboard.press("Enter");
    await waitForText(page, "Investigating");
    assert((await focused(page)) === "Pilot boat", `the keyboard is on the title: ${await focused(page)}`);
    await choose(page, "memory one");
    await waitForText(page, "The index is busy");
    memories = json({ memories: MEMORIES, unavailable: null });
    await clickButton(page, "Try again", "class='base-panel graph-facts'");
    await waitForText(page, "and why it is so.");
    assert((await focused(page)) === "Memory one", `the keyboard is on the title: ${await focused(page)}`);
  },

  "after an index run or a new memory the open facts are read again": async ({ page }) => {
    let passages = 6;
    await openWith(page, { "/api/document": async () => json({ ...DOCUMENT, chunks: passages }), "/api/memory/save": always({ id: "one", outcome: "saved" }) });
    await choose(page, "pilot");
    await waitForText(page, "6 passages");
    passages = 9;
    await openTab(page, "Memories");
    await clickButton(page, "New memory");
    await page.type(".memory-editor textarea", "The pilot boat is new.");
    await clickButton(page, "Save");
    await waitForText(page, "The memory is saved");
    await openTab(page, "Graph");
    await waitForText(page, "9 passages");
  },

  "the end of an index run keeps the notes that fit, and the keyboard with them": async ({ page }) => {
    const answers = { hasRun: false, isRunning: false, readings: 0 };
    const indexRun = () => ({ pid: 9, reindex: false, finished: !answers.isRunning, ok: !answers.isRunning, code: 0, log: "/tmp/index.log" });
    await openWith(page, {
      "/api/memory/reach": always({ reach: [{ doc_id: "pilot", title: "Pilot boat", uri: "a", relevance: 0.7124 }] }),
      "/api/graph": async () => { answers.readings += 1; return json(GRAPH); },
      "/api/index": async (_, request) => { if (request.method() === "POST") Object.assign(answers, { isRunning: true, hasRun: true }); return json(request.method() === "POST" ? { pid: 9, reindex: false } : { run: answers.hasRun ? indexRun() : null }, request.method() === "POST" ? 202 : 200); },
      "/api/progress": always({ idle: true }),
    });
    await openTab(page, "Health");
    await clickButton(page, "Index now");
    await waitForText(page, "Indexing…");
    await openTab(page, "Graph");
    await choose(page, "memory one");
    await page.waitForFunction((s) => document.querySelector(s).innerText.includes("Show the notes"), {}, FACTS);
    await page.focus(`${FACTS} > .text-button`);
    await page.keyboard.press("Enter");
    await waitForText(page, "Relevance 0.712");
    const before = answers.readings;
    answers.isRunning = false;
    for (let i = 0; i < 80 && answers.readings === before; i++) await pause(100);
    assert(answers.readings > before, "the end of the run reads the graph again");
    await page.waitForNetworkIdle({ idleTime: 400 });
    assert((await facts(page)).includes("Relevance 0.712"), `the notes that fit stay open: ${await facts(page)}`);
    assert((await focused(page)) === "Notes that fit this memory", `the keyboard stays: ${await focused(page)}`);
  },

  "a dot that the field chose stands in the middle of the drawing, beside its facts": async ({ page }) => {
    await page.setViewport({ width: 1400, height: 900 });
    await openWith(page);
    await page.waitForSelector("canvas");
    await settled(page);
    await choose(page, "quay");
    await pause(600);
    await settled(page);
    const at = await spotOf(page, "quay");
    const box = await page.$eval(DRAWING, (el) => { const { left, top, width, height } = el.getBoundingClientRect(); return { x: left + width / 2, y: top + height / 2 }; });
    assert(Math.abs(at.x - box.x) < 12 && Math.abs(at.y - box.y) < 12, JSON.stringify({ at, box }));
  },

  "text at 200 % fits a window of 320 px in each state": async ({ page }) => {
    const nodes = GRAPH.nodes.map((n) => (n.id === "pilot" ? { ...n, title: LONG } : n));
    await openWith(page, { "/api/graph": always({ ...GRAPH, nodes, entities_total: 1200, entities_shown: 300 }), "/api/document": always({ ...DOCUMENT, uri: `/notes/${LONG}.md` }), "/api/memory/reach": always({ reach: [{ doc_id: "pilot", title: LONG, uri: "a", relevance: 0.7 }] }) });
    await choose(page, "super");
    await waitForText(page, "Investigating");
    await assertFitsLargeText(page, "the facts of a note");
    const [value, panel] = await page.evaluate((s) => [document.querySelector(`${s} dd`), document.querySelector(s)].map((el) => el.getBoundingClientRect().width), FACTS);
    assert(value > panel * 0.8, `a fact has the width of the page: ${value} of ${panel}`);
    await page.type(FIELD, "t");
    await assertFitsLargeText(page, "the list of dots");
    await choose(page, "memory one");
    await clickButton(page, "Show the notes that fit this memory");
    await waitForText(page, "Relevance 0.700");
    await assertFitsLargeText(page, "the facts of a memory");
    await answerInstead(page, { "/api/graph": always(null, 500) });
    await page.select("[data-testid=min-docs]", "10");
    await waitForText(page, "The drawing below is from before.");
    await assertFitsLargeText(page, "a graph that cannot be read");
    await answerInstead(page, { "/api/graph": always(NONE) });
    await reloadPage(page);
    await waitForText(page, "No notes are indexed yet");
    await assertFitsLargeText(page, "the graph without notes");
  },

  "a long title never pushes Close out of the facts": async ({ page }) => {
    await openWith(page, { "/api/graph": always({ ...NONE, nodes: [note("long", LONG)] }) });
    await choose(page, "super");
    const [button, title] = await page.evaluate((s) => [`${s} > header > button`, `${s} > header`].map((x) => document.querySelector(x)).map((el) => ({ right: el.getBoundingClientRect().right, over: el.scrollWidth - el.clientWidth })), FACTS);
    assert(button.right <= title.right && title.over <= 0, JSON.stringify({ button, title }));
  },

  "the drawing keeps its dark ground when the system chooses the colours": async ({ page }) => {
    await openWith(page);
    await page.waitForSelector("canvas");
    const session = await page.createCDPSession();
    await session.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }] });
    const ground = await page.$eval(DRAWING, (el) => getComputedStyle(el).backgroundColor);
    await session.send("Emulation.setEmulatedMedia", { features: [] });
    assert(ground === "rgb(46, 54, 60)", `light names need a dark ground: ${ground}`);
  },
};
