import { assert, clickButton, openTab, reloadPage, searchFor, waitForText } from "../helpers.mjs";
import { FACTS, FIELD, DRAWING, PROJECT, NONE, note, memory, GRAPH, json, always, openWith, oneLine, facts, legend, described, options, isShown, choose, linked, zoomOf, settled, spotOf, pointAt, clickOn } from "../graph-page.mjs";
import { focused, indexHarbour } from "../harbour.mjs";
import { assertPlain } from "../measure.mjs";

export const fresh = true;
export const allowErrors = [/status of 500/, /status of 503/];

export const tests = {
  "with no notes the page says where the graph comes from, and has two ways to begin": async ({ page }) => {
    await clickButton(page, "Skip setup");
    await waitForText(page, "No notes are indexed yet");
    assert((await page.$("canvas")) === null && (await page.$(".graph-controls")) === null, "there is nothing to control");
    await assertPlain(page, "the graph without notes");
    await clickButton(page, "Add a folder");
    await page.waitForFunction(() => document.querySelector("[data-testid=settings] h2")?.innerText === "Sources", { timeout: 10_000 });
    await openTab(page, "Graph");
    await clickButton(page, "Open guided setup");
    await page.waitForSelector("[data-testid=onboarding]");
  },

  "memories without notes are drawn, and the page still says that no notes are indexed": async ({ page }) => {
    const nodes = GRAPH.nodes.filter((n) => n.source_type === "memory");
    await openWith(page, { "/api/graph": always({ ...NONE, nodes }) });
    await waitForText(page, "No notes are indexed yet");
    await page.waitForSelector("canvas");
    assert((await legend(page)) === "2 memories", await legend(page));
    await assertPlain(page, "a graph of memories only");
  },

  "the page says what is drawn, in words for everyone": async ({ page }) => {
    await openWith(page);
    await page.waitForSelector("canvas");
    assert((await legend(page)) === "6 notes 2 past sessions (Claude Code, Codex), not shown 2 tags 1 name 2 memories 1 project", await legend(page));
    assert((await described(page)) === "A drawing of 6 notes, 2 tags, 1 name, 2 memories and 1 project. To choose a dot by its name, use the field “Find a dot”.", await described(page));
    assert((await page.$eval(DRAWING, (el) => el.getAttribute("role"))) === "img", "the drawing is an image for a screen reader");
    await assertPlain(page, "the graph");
  },

  "past sessions and names come and go with their boxes": async ({ page }) => {
    await openWith(page, { "/api/graph": always({ ...GRAPH, entities_total: 1200, entities_shown: 300 }) });
    await page.waitForSelector("canvas");
    assert(await page.$eval("[data-testid=toggle-entities]", (el) => el.checked), "names are shown at first");
    assert(!(await page.$eval("[data-testid=toggle-sessions]", (el) => el.checked)), "past sessions are not");
    const controls = oneLine(await page.$eval(".graph-controls", (el) => el.innerText));
    assert(controls.includes("Past sessions (2)") && controls.includes("The 300 most used of 1,200"), controls);
    await page.click("[data-testid=toggle-sessions]");
    assert(/2 past sessions, /.test(await described(page)) && !(await legend(page)).includes("not shown"), await described(page));
    await page.click("[data-testid=toggle-entities]");
    assert(!/name[, ]/.test((await described(page)).split(".")[0]) && (await legend(page)).includes("1 name, not shown"), await described(page));
    assert((await page.$("[data-testid=min-docs]")) === null && (await page.$("[data-testid=entities-capped]")) === null, "what belongs to the names goes with them");
  },

  "the least number of notes is asked of rhebok": async ({ page }) => {
    const asked = [];
    await openWith(page, { "/api/graph": async (_, request) => { asked.push(new URL(request.url()).search); return json(GRAPH); } });
    await page.waitForSelector("canvas");
    await page.select("[data-testid=min-docs]", "5");
    await page.waitForFunction(() => document.querySelector("[data-testid=min-docs]").value === "5");
    await page.waitForNetworkIdle({ idleTime: 300 });
    assert(asked.join() === "?min_docs=2,?min_docs=5", asked.join());
  },

  "the field finds a dot with the keyboard, moves the drawing to it and opens its facts": async ({ page }) => {
    await openWith(page);
    await page.waitForSelector(FIELD);
    const before = await settled(page);
    await page.focus(FIELD);
    await page.keyboard.press("ArrowDown");
    assert((await options(page)).length === 12, `all that is drawn: ${(await options(page)).join("; ")}`);
    await page.keyboard.press("Escape");
    assert(!(await isShown(page, ".graph-found")), "Escape closes the list");
    await page.type(FIELD, "read");
    assert((await options(page)).join("; ") === "README, 1 of 2 | Note; README, 2 of 2 | Note", (await options(page)).join("; "));
    await page.keyboard.press("ArrowDown");
    assert((await page.$eval("[aria-selected=true]", (el) => el.innerText)).startsWith("README, 2 of 2"), "the arrow moves on");
    assert((await page.$eval(FIELD, (el) => document.getElementById(el.getAttribute("aria-activedescendant")).innerText)).startsWith("README, 2 of 2"), "and the field says so");
    await page.$eval(FIELD, (el) => el.blur());
    assert(!(await isShown(page, ".graph-found")), "the list closes behind you");
    await choose(page, "quay");
    assert((await focused(page)) === "North quay", `the keyboard is on the facts: ${await focused(page)}`);
    assert((await page.$eval(FIELD, (el) => el.value)) === "", "the field is empty for the next one");
    const after = await settled(page);
    assert(after.k >= 1.5 && JSON.stringify(after) !== JSON.stringify(before), `the drawing moved: ${JSON.stringify({ before, after })}`);
    await page.keyboard.press("Tab");
    assert(/^Close/.test(await focused(page)), await focused(page));
    await page.keyboard.press("Enter");
    assert((await page.$(FACTS)) === null && (await focused(page)) === "Find a dot", `back in the field: ${await focused(page)}`);
  },

  "the list of the field can be used with the mouse, and says when it finds nothing": async ({ page }) => {
    await openWith(page);
    await page.waitForSelector(FIELD);
    await page.click(FIELD);
    await page.type(FIELD, "tide");
    await assertPlain(page, "the list of dots");
    await page.click("[role=option]");
    assert((await facts(page)).startsWith("Tide tables Note, from a PDF"), await facts(page));
    await page.type(FIELD, "crane");
    await waitForText(page, "No dot has this in its name. Not shown now: past sessions.");
    await page.keyboard.press("Enter");
    assert((await facts(page)).startsWith("Tide tables"), "nothing else is chosen");
    await page.keyboard.press("Escape");
    await page.keyboard.press("Escape");
    assert((await page.$eval(FIELD, (el) => el.value)) === "", "Escape clears the field");
  },

  "a click on a dot opens its facts, and Close gives the keyboard back to the drawing": async ({ page }) => {
    await openWith(page);
    await page.waitForSelector("canvas");
    await clickOn(page, "quay");
    await page.waitForSelector(FACTS);
    assert((await facts(page)).startsWith("North quay Note, from a web page"), await facts(page));
    assert((await focused(page)) === "North quay", await focused(page));
    await clickButton(page, "Close the facts of this dot");
    assert(await page.$eval(DRAWING, (el) => document.activeElement === el), `the keyboard is on the drawing: ${await focused(page)}`);
  },

  "a dot at the edge stays in view when its facts take room from the drawing": async ({ page }) => {
    await openWith(page);
    await page.waitForSelector("canvas");
    await settled(page);
    const { x, y } = await spotOf(page, "quay");
    const box = await page.$eval(DRAWING, (el) => { const { left, top, right } = el.getBoundingClientRect(); return { left, top, right }; });
    await page.mouse.move(box.left + 8, box.top + 8);
    await page.mouse.down();
    await page.mouse.move(box.left + 8 + box.right - 30 - x, box.top + 8, { steps: 10 });
    await page.mouse.up();
    await clickOn(page, "quay");
    await page.waitForSelector(FACTS);
    await settled(page);
    const at = await spotOf(page, "quay");
    const right = await page.$eval(DRAWING, (el) => el.getBoundingClientRect().right);
    assert(right < box.right && at.x > box.left && at.x < right, `the dot is at ${Math.round(at.x)}, ${Math.round(at.y)} (it was at ${Math.round(y)} down), the drawing ends at ${Math.round(right)}`);
  },

  "the names in the drawing are 14 px on the screen, and the chosen one is always there": async ({ page }) => {
    await page.evaluateOnNewDocument(() => {
      window.written = [];
      const write = CanvasRenderingContext2D.prototype.fillText;
      CanvasRenderingContext2D.prototype.fillText = function (text, ...at) {
        window.written.push({ text, font: this.font, size: (parseFloat(this.font) * this.getTransform().a) / window.devicePixelRatio });
        return write.call(this, text, ...at);
      };
    });
    await openWith(page);
    await choose(page, "kendall");
    await page.waitForFunction(() => window.written.some(({ text }) => text === "Graham Kendall (person)"), { timeout: 5_000 });
    const far = await page.evaluate(() => window.written.filter(({ font, size }) => Math.abs(size - 14) > 0.1 || !font.includes("IBM Plex Sans")));
    assert(far.length === 0, `names that are not 14 px: ${JSON.stringify(far.slice(0, 3))}`);
    await page.mouse.move(600, 500);
    await page.mouse.wheel({ deltaY: 900 });
    await settled(page);
    assert((await zoomOf(page)).k < 1, "the drawing is small now");
    await page.evaluate(() => { window.written = []; });
    await page.waitForFunction(() => window.written.length > 0, { timeout: 5_000 });
    const names = await page.evaluate(() => [...new Set(window.written.map(({ text }) => text))].join());
    assert(names === "Graham Kendall (person)", `only the chosen name is left: ${names}`);
  },

  "the facts of a note name its links, its tags and its names once, and each can be chosen": async ({ page }) => {
    await openWith(page);
    await choose(page, "pilot");
    await waitForText(page, "Investigating");
    const text = await facts(page);
    assert(text.includes("Path /notes/harbour/pilot-boat.md") && text.includes("Status Investigating (vault says “proposed”)") && text.includes("6 passages, 1 link to it"), text);
    const links = await linked(page, "Linked notes");
    assert(links.join("; ") === "North quay | This note links to it; README, 1 of 2 | It links to this note; Tide tables | They link to each other", links.join("; "));
    assert((await linked(page, "Tags")).join() === "#harbour" && (await linked(page, "Names in it")).join() === "Graham Kendall", text);
    await assertPlain(page, "the facts of a note");
    await clickButton(page, "Tide tables");
    assert((await focused(page)) === "Tide tables", `the keyboard follows: ${await focused(page)}`);
    await clickButton(page, "#harbour");
    assert((await facts(page)).startsWith("#harbour Tag") && (await linked(page, "Notes with this tag")).join("; ") === "Pilot boat; Tide tables | Note, from a PDF", await facts(page));
    await clickButton(page, "Pilot boat");
    await clickButton(page, "Graham Kendall");
    assert((await facts(page)).startsWith("Graham Kendall Name, person") && (await linked(page, "Notes with this name")).length === 2, await facts(page));
    await clickButton(page, "Close the facts of this dot");
    assert((await focused(page)) === "Find a dot", `back where it began: ${await focused(page)}`);
  },

  "a dot without links says so": async ({ page }) => {
    await openWith(page);
    await choose(page, "pontoon");
    assert((await facts(page)).includes("Linked notes No note is linked to this one."), await facts(page));
    await choose(page, "#unused");
    assert((await facts(page)).includes("No note has this tag."), await facts(page));
  },

  "facts of a note that do not come say why": async ({ page }) => {
    let answer = json({ error: "no such document" });
    await openWith(page, { "/api/document": async () => answer });
    await choose(page, "pilot");
    await waitForText(page, "no such document");
    answer = json(null, 500);
    await choose(page, "pontoon");
    await waitForText(page, "rhebok gave no reason, only the number 500.");
  },

  "a memory shows its words, its facts and the notes that fit it": async ({ page }) => {
    let answer = json({ error: "Ollama is not running" });
    await openWith(page, { "/api/memory/reach": async () => answer });
    await choose(page, "memory one");
    await waitForText(page, "and why it is so.");
    const text = await facts(page);
    assert(text.startsWith("Memory one Memory, lesson Memory one and why it is so. Saved 3 November 2026, "), text);
    assert(text.includes(`Saved by rhebok, from a past session Applies to ${PROJECT} Confidence 90 of 100 Session s-42`), text);
    assert((await linked(page, "Belongs to")).join("; ") === `${PROJECT} | Project; Repair of the crane | Past session`, (await linked(page, "Belongs to")).join("; "));
    await clickButton(page, "Show the notes that fit this memory");
    await waitForText(page, "rhebok could not look for notes");
    await waitForText(page, "Ollama is not running");
    answer = json({ reach: [{ doc_id: "pilot", title: "Pilot boat", uri: "a", relevance: 0.7124 }, { doc_id: "other", title: "A note without a dot", uri: "b", relevance: 0.5 }] });
    await page.focus(`${FACTS} > .text-button`);
    await page.keyboard.press("Enter");
    await waitForText(page, "Relevance 0.712");
    assert((await focused(page)) === "Notes that fit this memory", `the keyboard is on what came: ${await focused(page)}`);
    assert((await linked(page, "Notes that fit this memory")).length === 2, await facts(page));
    await assertPlain(page, "the facts of a memory");
    await clickButton(page, "Pilot boat");
    assert((await focused(page)) === "Pilot boat", await focused(page));
    answer = json({ reach: [] });
    await choose(page, "memory two");
    assert((await linked(page, "Belongs to")).join().includes("The past session it was saved from, which is not indexed"), await facts(page));
    assert((await facts(page)).includes("Applies to Every project"), await facts(page));
    await clickButton(page, "Show the notes that fit this memory");
    await waitForText(page, "No note fits it.");
  },

  "an answer for one memory never stands under another one": async ({ page }) => {
    let answer;
    await openWith(page, { "/api/memory/reach": () => new Promise((resolve) => { answer = () => resolve(json({ reach: [{ doc_id: "x", title: "Too late", uri: "x", relevance: 0.9 }] })); }) });
    await choose(page, "memory one");
    await clickButton(page, "Show the notes that fit this memory");
    await waitForText(page, "Looking for notes…");
    await choose(page, "memory two");
    answer();
    await page.waitForNetworkIdle({ idleTime: 300 });
    assert(!(await facts(page)).includes("Too late") && (await facts(page)).includes("Show the notes that fit this memory"), await facts(page));
  },

  "a memory that cannot be read, or is gone, says so": async ({ page }) => {
    await openWith(page, { "/api/memories": always({ memories: [], unavailable: "the memory store is damaged" }) });
    await choose(page, "memory one");
    await waitForText(page, "the memory store is damaged");
    await openWith(page, { "/api/memories": always({ memories: [], unavailable: null }) });
    await choose(page, "memory one");
    await waitForText(page, "This memory could not be found.");
  },

  "a project shows its path and its memories": async ({ page }) => {
    await openWith(page);
    await choose(page, "/work");
    const text = await facts(page);
    assert(text === `${PROJECT} Project Path ${PROJECT} Memories 1 Memories for this project Memory one Memory, lesson`, text);
    await assertPlain(page, "the facts of a project");
  },

  "a past session that is linked can be opened while the drawing hides it": async ({ page }) => {
    await openWith(page);
    await choose(page, "memory one");
    await clickButton(page, "Repair of the crane");
    assert((await facts(page)).startsWith("Repair of the crane Past session with Codex The drawing does not show this dot, because “Past sessions” is off."), await facts(page));
    assert((await page.$eval(`${FACTS} [data-agent]`, (el) => el.dataset.agent)) === "codex", "the agent is marked");
    await page.click("[data-testid=toggle-sessions]");
    assert(!(await facts(page)).includes("The drawing does not show"), await facts(page));
    await choose(page, "kendall");
    await page.click("[data-testid=toggle-entities]");
    assert((await facts(page)).includes("because “Names” is off."), await facts(page));
  },

  "what the last search found has a ring, and the page says how many": async ({ page, sandbox }) => {
    await indexHarbour(sandbox);
    await reloadPage(page);
    await page.waitForSelector("canvas", { timeout: 15_000 });
    assert(!(await legend(page)).includes("last search"), await legend(page));
    await searchFor(page, "read the tide tables on paper");
    await openTab(page, "Graph");
    assert(/\d+ dots? that your last search found/.test(await legend(page)), await legend(page));
  },

  "a new memory reads the graph again, and the drawing keeps its size": async ({ page }) => {
    let asked = 0;
    let graph = GRAPH;
    await openWith(page, { "/api/graph": async () => { asked += 1; return json(graph); }, "/api/memory/save": always({ id: "one", outcome: "saved" }) });
    await choose(page, "kendall");
    const size = () => page.$eval("canvas", (el) => `${el.width} by ${el.height}`);
    await settled(page);
    const before = await size();
    graph = { ...GRAPH, entities: [], entities_total: 0, entities_shown: 0, edges: GRAPH.edges.filter((e) => e.kind !== "mentions") };
    await openTab(page, "Memories");
    await clickButton(page, "New memory");
    await page.type(".memory-editor textarea", "The crane is new.");
    await clickButton(page, "Save");
    await waitForText(page, "The memory is saved");
    assert(asked === 2, `the graph was read ${asked} times`);
    await openTab(page, "Graph");
    await waitForText(page, "This dot is not in the graph any more.");
    assert((await size()) === before && !before.startsWith("0"), `${before}, then ${await size()}`);
  },

  "a graph that cannot be read says why, and can be asked for again": async ({ page }) => {
    let answer = json({ error: "the store is broken", stable: true }, 500);
    await openWith(page, { "/api/graph": async () => answer });
    await waitForText(page, "rhebok could not read the graph");
    await waitForText(page, "the store is broken");
    await assertPlain(page, "a graph that cannot be read");
    answer = json(GRAPH);
    await page.focus(".base-notice button");
    await page.keyboard.press("Enter");
    await page.waitForSelector("canvas");
    assert(await page.$eval(".graph", (el) => document.activeElement === el), `the keyboard stays on the page: ${await focused(page)}`);
    answer = json(null, 500);
    await page.select("[data-testid=min-docs]", "1");
    await waitForText(page, "The drawing below is from before.");
    assert(await isShown(page, "canvas"), "the drawing stays");
  },

  "the whole drawing comes back into view": async ({ page }) => {
    await openWith(page);
    await choose(page, "quay");
    await settled(page);
    await page.mouse.move(700, 500);
    await page.mouse.wheel({ deltaY: -1500 });
    const near = await settled(page);
    await clickButton(page, "Show the whole drawing");
    await new Promise((resolve) => setTimeout(resolve, 600));
    const whole = await settled(page);
    assert(whole.k < near.k && whole.k <= 2, JSON.stringify({ near, whole }));
  },

  "in a wide window the facts stand beside the drawing and the page fits the window; in a narrow one they stand below it": async ({ page }) => {
    await page.setViewport({ width: 1400, height: 900 });
    await openWith(page);
    await choose(page, "pilot");
    const boxes = () => page.evaluate((selectors) => selectors.map((s) => { const { top, right, bottom, left, width, height } = document.querySelector(s).getBoundingClientRect(); return { top, right, bottom, left, width, height }; }), [DRAWING, FACTS]);
    const [wide, beside] = await boxes();
    assert(beside.left > wide.right && Math.abs(beside.width - 352) < 2 && Math.abs(beside.top - wide.top) < 2, JSON.stringify({ wide, beside }));
    assert(await page.evaluate(() => document.documentElement.scrollHeight <= window.innerHeight), "the page is not longer than the window");
    assert(wide.height > 500, `the drawing takes what is left: ${wide.height}`);
    await page.setViewport({ width: 390, height: 800 });
    await openWith(page);
    await choose(page, "pilot");
    const [narrow, below] = await boxes();
    assert(below.top > narrow.bottom && narrow.height >= 320, JSON.stringify({ narrow, below }));
    assert(below.top < 800 && below.top > 0, `the facts are in the window: ${below.top}`);
  },

  "the words of a note are never read as code": async ({ page }) => {
    await openWith(page, { "/api/graph": always({ ...NONE, nodes: [note("x", "<img src=x onerror=\"window.wasRun=true\"> & more")] }) });
    await page.waitForSelector("canvas");
    await pointAt(page, "x");
    const tip = await page.$eval(".float-tooltip-kap", (el) => ({ text: el.innerText, size: getComputedStyle(el.firstElementChild).fontSize, images: el.querySelectorAll("img").length }));
    assert(tip.text.startsWith("<img") && tip.images === 0 && tip.size === "14px" && !(await page.evaluate(() => window.wasRun)), JSON.stringify(tip));
  },
};
