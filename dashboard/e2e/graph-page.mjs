import { reloadPage } from "./helpers.mjs";
import { answerInstead, json } from "./harbour.mjs";

export { json };

export const FACTS = ".graph-facts";
export const FIELD = "[role=combobox]";
export const DRAWING = ".graph-drawing";
export const DAY = Date.UTC(2026, 10, 3, 12) / 1000;
export const PROJECT = "/work/a-very-long-folder-name-for-a-project-that-nobody-shortened/harbour";
export const NONE = { nodes: [], entities: [], entities_total: 0, entities_shown: 0, tags: [], edges: [] };

export const note = (id, title, source_type = "markdown", more = {}) => ({ id, title, source_type, chunks: 2, inbound: 0, ...more });

export const memory = (id, kind, more = {}) => ({
  id, uri: `memory://x/${id}/1`, doc_id: `doc-${id}`, title: `Memory ${id}`, text: `Memory ${id}\nand why it is so.`, project_name: null,
  facts: { kind, created: DAY, project: null, origin: "user", confidence: 90, session: null, ...more },
});

export const MEMORIES = [memory("one", "lesson", { project: PROJECT, session: "s-42", origin: "distill" }), memory("two", "fact")];

export const GRAPH = {
  nodes: [
    note("pilot", "Pilot boat"), note("tides", "Tide tables", "pdf"), note("quay", "North quay", "web"), note("alone", "Pontoon"),
    note("readme1", "README"), note("readme2", "README"),
    note("s1", "Repair of the crane", "transcript", { agent: "codex" }), note("s2", "Repair of the light", "transcript", { agent: "claude-code" }),
    ...MEMORIES.map((m) => note(m.doc_id, m.title, "memory", { memory_kind: m.facts.kind, memory_id: m.id })),
    note(`project:${PROJECT}`, PROJECT, "project"),
  ],
  entities: [{ id: "entity:kendall", name: "Graham Kendall", kind: "person", docs: 2 }],
  entities_total: 1, entities_shown: 1,
  tags: ["harbour", "unused"],
  edges: [
    { from: "pilot", to: "tides", kind: "wikilink" }, { from: "pilot", to: "tides", kind: "superseded-by" },
    { from: "tides", to: "pilot", kind: "wikilink" }, { from: "pilot", to: "quay", kind: "wikilink" }, { from: "readme1", to: "pilot", kind: "wikilink" },
    { from: "pilot", to: "harbour", kind: "tagged" }, { from: "tides", to: "harbour", kind: "tagged" },
    { from: "pilot", to: "entity:kendall", kind: "mentions" }, { from: "quay", to: "entity:kendall", kind: "mentions" },
    { from: "doc-one", to: `project:${PROJECT}`, kind: "scoped-to" }, { from: "doc-one", to: "s1", kind: "distilled-from" }, { from: "doc-two", to: "gone", kind: "distilled-from" },
  ],
};

export const DOCUMENT = { id: "pilot", uri: "/notes/harbour/pilot-boat.md", title: "Pilot boat", source_type: "markdown", indexed_at: DAY, chunks: 6, inbound: 1, status: "proposed", lifecycle: "Investigating" };

export const always = (body, status) => async () => json(body, status);

export async function openWith(page, answers = {}) {
  await answerInstead(page, {
    "/api/graph": always(GRAPH), "/api/memories": always({ memories: MEMORIES, unavailable: null }), "/api/document": always(DOCUMENT), ...answers,
  });
  await page.evaluate(() => localStorage.setItem("rhebok.setup.dismissed", "1"));
  await reloadPage(page);
}

export const oneLine = (text) => text.replace(/\s+/g, " ").trim();
export const facts = async (page) => oneLine(await page.$eval(FACTS, (el) => el.innerText)).replace(" Close the facts of this dot", "");
export const legend = async (page) => oneLine(await page.$eval(".graph-legend", (el) => el.innerText));
export const described = (page) => page.$eval(DRAWING, (el) => el.getAttribute("aria-label"));
export const options = (page) => page.$$eval("[role=option]", (all) => all.map((el) => el.innerText.replace(/\n+/g, " | ")));
export const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
export const isShown = (page, selector) => page.$eval(selector, (el) => el.checkVisibility());

export async function choose(page, words) {
  await page.waitForSelector(FIELD);
  await page.click(FIELD, { count: 3 });
  await page.type(FIELD, words);
  await page.keyboard.press("Enter");
  await page.waitForSelector(FACTS);
}

export async function linked(page, heading) {
  return page.$$eval(`${FACTS} section`, (all, name) => {
    const list = all.find((el) => el.querySelector("h3")?.innerText === name);
    return list ? [...list.querySelectorAll("li")].map((el) => el.innerText.replace(/\n+/g, " | ")) : null;
  }, heading);
}

export const zoomOf = (page) => page.$eval("canvas", ({ __zoom: { k, x, y } }) => ({ k: Number(k.toFixed(2)), x: Math.round(x), y: Math.round(y) }));

export async function settled(page) {
  let last = null;
  for (let i = 0; i < 60; i++) {
    const now = JSON.stringify(await zoomOf(page));
    if (now === last) return JSON.parse(now);
    last = now;
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  throw new Error(`the drawing does not come to rest: ${last}`);
}

export const spotOf = (page, id) => page.$eval("canvas", (canvas, wanted) => {
  const host = canvas.closest(".force-graph-container").parentElement;
  let fiber = host[Object.keys(host).find((key) => key.startsWith("__reactFiber"))];
  while (!fiber.memoizedProps?.graphData) fiber = fiber.return;
  const { x, y } = fiber.memoizedProps.graphData.nodes.find((node) => node.id === wanted);
  const { left, top } = canvas.getBoundingClientRect();
  const { k, x: right, y: down } = canvas.__zoom;
  return { x: left + right + k * x, y: top + down + k * y };
}, id);

const drawn = (page) => page.$eval("canvas", (canvas) => {
  const host = canvas.closest(".force-graph-container").parentElement;
  let fiber = host[Object.keys(host).find((key) => key.startsWith("__reactFiber"))];
  while (!fiber.memoizedProps?.graphData) fiber = fiber.return;
  const { k, x: right, y: down } = canvas.__zoom;
  const { width, height } = canvas.getBoundingClientRect();
  return { width, height, dots: fiber.memoizedProps.graphData.nodes.map(({ id, x, y }) => ({ id, x: x * k + right, y: y * k + down })) };
});

export async function outside(page) {
  const { width, height, dots } = await drawn(page);
  const isInside = (place, length) => place > 0 && place < length;
  return dots.filter(({ x, y }) => !isInside(x, width) || !isInside(y, height)).map(({ id }) => id);
}

export async function fillsTheField(page) {
  const { width, height, dots } = await drawn(page);
  const spread = (places) => Math.max(...places) - Math.min(...places);
  return Math.max(spread(dots.map(({ x }) => x)) / width, spread(dots.map(({ y }) => y)) / height) > 0.4;
}

export async function pointAt(page, id) {
  for (let i = 0; i < 40; i++) {
    const { x, y } = await spotOf(page, id);
    await page.mouse.move(x, y);
    await new Promise((resolve) => setTimeout(resolve, 200));
    if (await page.$eval(".float-tooltip-kap", (el) => el.innerText !== "")) return { x, y };
  }
  throw new Error(`the dot “${id}” does not answer to the mouse`);
}

export async function clickOn(page, id) {
  const { x, y } = await pointAt(page, id);
  await page.mouse.click(x, y);
}
