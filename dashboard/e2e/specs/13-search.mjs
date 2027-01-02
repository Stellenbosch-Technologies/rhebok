import { assert, clickButton, openStages, openTab, reloadPage, searchFor, waitForText } from "../helpers.mjs";
import {
  agent, answerInstead, BREAKWATER, changed, connect, CRANE, FIELD, focused, HARBOUR, headline, indexHarbour, json, LONG_TITLE, PONTOON, sentRows, summary, TIDES,
} from "../harbour.mjs";

export const fresh = true;
export const allowErrors = [/status of 500/, /status of 503/];

const WIDTHS = [320, 390, 600, 768, 1000, 1400];

const isWiderThanWindow = (page) => page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
const countOf = (answer, stage) => answer.stages.find((s) => s.name === stage)?.hits.length ?? 0;

export const tests = {
  "a search before anything is indexed leads to the setup, and the keyboard goes along": async ({ page }) => {
    await page.waitForSelector("[data-testid=setup-steps]", { timeout: 10_000 });
    await openTab(page, "Search");
    const input = await page.waitForSelector(`input[aria-label="${FIELD}"]`);
    await input.type(HARBOUR);
    await page.keyboard.press("Enter");
    await waitForText(page, "Nothing is indexed yet");
    await page.focus("[role=alert] button");
    await page.keyboard.press("Enter");
    await page.waitForSelector("[data-testid=setup-steps]", { timeout: 5_000 });
    assert(await page.evaluate(() => document.activeElement.tagName === "MAIN"), `the keyboard is in the setup: ${await focused(page)}`);
    await clickButton(page, "Skip setup");
    await page.waitForFunction(() => !document.querySelector("[data-testid=setup-steps]"), { timeout: 5_000 });
    assert(await page.evaluate(() => document.activeElement.tagName === "MAIN"), `and back on the page: ${await focused(page)}`);
  },

  "the first visit says what the page is for": async ({ page, sandbox }) => {
    await indexHarbour(sandbox);
    await reloadPage(page);
    await openTab(page, "Search");
    await waitForText(page, "See what goes to your agent");
    assert((await page.$("[data-testid=search-summary]")) === null, "no answer is shown before a question");
    assert((await page.$$("[role=status]")).length > 0, "the place where answers are announced is there before the first one");
    let asked = 0;
    page.on("request", (request) => { asked += request.url().includes("/api/search") ? 1 : 0; });
    await page.focus(`input[aria-label="${FIELD}"]`);
    await page.keyboard.press("Enter");
    await new Promise((r) => setTimeout(r, 200));
    assert(asked === 0 && (await focused(page)) === FIELD, `an empty question asks nothing: ${asked}`);
    await searchFor(page, HARBOUR);
    assert(!(await page.evaluate(() => document.body.innerText)).includes("See what goes to your agent"), "the first words are gone after an answer");
  },

  "the list shows the notes that go to the agent, each with its relevance and how it was found": async ({ page }) => {
    await connect(page, agent("claude-code", true));
    await searchFor(page, HARBOUR);
    const state = await page.evaluate(() => ({
      focus: document.activeElement.getAttribute("aria-label"),
      announced: document.querySelector("[data-testid=search-summary] [role=status]").innerText,
    }));
    assert(state.focus === FIELD, `the field keeps the focus: ${state.focus}`);
    assert(state.announced.includes("go to your agent"), `a screen reader hears the answer: ${state.announced}`);
    const [, count] = (await headline(page)).match(/^(\d+) notes go to your agent$/) ?? [];
    assert(Number(count) > 6, `the question no longer sends more than six notes: ${await headline(page)}`);
    assert((await sentRows(page)).length === 6, `the list starts with six: ${(await sentRows(page)).length}`);
    await clickButton(page, `Show the other ${count - 6}`);
    const rows = await sentRows(page);
    assert(rows.length === Number(count), "the list then has every note that is sent");
    assert(rows[6].startsWith((await focused(page)).split("\n")[0]), `the focus goes to the first note that came in: ${await focused(page)}`);
    await clickButton(page, "Show only the first 6");
    assert((await sentRows(page)).length === 6, "and it folds again");
    const proofs = await page.$$eval(".base-proof", (all) => all.map((el) => el.innerText));
    assert(proofs.length === 3, `the first three come with their proof: ${proofs.length}`);
    for (const proof of proofs) assert(/^Relevance 0\.\d{3}/.test(proof) && /Found by meaning and by word\./.test(proof), proof);
  },

  "an opened note shows its text and its file, without its title a second time": async ({ page }) => {
    await searchFor(page, HARBOUR);
    const names = await page.$$eval(".hit-more", (all) => all.map((el) => el.getAttribute("aria-labelledby").split(" ").map((id) => document.getElementById(id).innerText.replace(/\u2060/g, "").trim()).join(" ")));
    assert(names.length === 3 && names.every((name) => /^Show more Harbour log \d+$/.test(name)), `each button names its note: ${JSON.stringify(names)}`);
    await clickButton(page, "Show more");
    await page.waitForSelector(".hits [data-hit] dl", { timeout: 5_000 });
    const text = await page.$eval(".hits .hit-text", (el) => el.innerText);
    assert(text.startsWith("The pilot boat met"), `the text starts with the note's own words:\n${text}`);
    assert((await page.$eval(".hits dl", (el) => el.innerText)).includes("harbour-log-"), "the file is named");
    await clickButton(page, "Show less");
    assert((await page.$(".hits .hit-text")) === null, "the note closes again");
  },

  "a saved memory says what it is and for which folder, and names no file": async ({ page }) => {
    await searchFor(page, CRANE);
    const [first] = await sentRows(page);
    assert(first.startsWith("The crane"), `the memory comes first:\n${first}`);
    assert(first.includes("Found by meaning and by word.") && /A saved fact, for the folder “[^”]+”\./.test(first), first);
    await clickButton(page, "Show more");
    await new Promise((r) => setTimeout(r, 300));
    const open = await page.$eval("[data-hit]", (el) => el.innerText);
    assert(!open.includes("unknown document") && !open.includes("Path"), `a memory has no file:\n${open}`);
    await openStages(page);
    assert((await page.$eval("[data-testid=vector-column]", (el) => el.innerText)).includes("A saved fact"), "the stages say it too");
  },

  "a memory further down the list names its folder without being opened": async ({ page }) => {
    await answerInstead(page, {
      "/api/search": changed((answer) => {
        const pool = answer.stages.find((s) => s.name === "fused").hits;
        const memory = pool.find((h) => h.memory_kind);
        const notes = pool.filter((h) => !h.memory_kind).slice(0, 4);
        const fused = [...notes, memory];
        return { ...answer, fused, injected: fused.map((h) => h.chunk_id), cut: null };
      }),
    });
    await searchFor(page, CRANE);
    const last = (await sentRows(page)).at(-1);
    assert(/^The crane for the folder “[^”]+”/.test(last.replace(/\n/g, " ")), last);
  },

  "a new answer keeps the keyboard on the page, and the same question keeps what is open": async ({ page }) => {
    await searchFor(page, HARBOUR);
    await clickButton(page, "Show more");
    await page.waitForSelector(".hits dl", { timeout: 5_000 });
    const again = page.waitForResponse((response) => response.url().includes("/api/search"));
    await page.focus(`input[aria-label="${FIELD}"]`);
    await page.keyboard.press("Enter");
    await again;
    await new Promise((r) => setTimeout(r, 150));
    assert((await page.$(".hits .hit-text")) !== null, "the opened note stays open for the same question");
    await page.setRequestInterception(true);
    let held;
    let next = new Promise((resolve) => (held = resolve));
    page.on("request", (request) => (request.url().includes("/api/search") ? held(request) : request.continue()));
    const askWithFocusOnANote = async (question) => {
      const input = await page.$(`input[aria-label="${FIELD}"]`);
      await input.click({ count: 3 });
      await input.type(question);
      await page.keyboard.press("Enter");
      const request = await next;
      next = new Promise((resolve) => (held = resolve));
      await page.focus(".hits .hit-more");
      return request;
    };
    const answered = await askWithFocusOnANote(TIDES);
    const before = await headline(page);
    await answered.continue();
    await page.waitForFunction((old) => document.querySelector("[data-testid=search-summary] h1").innerText !== old, { timeout: 5_000 }, before);
    assert((await focused(page)) === FIELD, `the focus goes to the field: ${await focused(page)}`);
    const refused = await askWithFocusOnANote(HARBOUR);
    await refused.respond({ status: 500, contentType: "application/json", body: "{}" });
    await page.waitForSelector("[role=alert]", { timeout: 5_000 });
    assert((await focused(page)) === FIELD, `also after a search that failed: ${await focused(page)}`);
  },

  "a click on plain words leaves the keyboard where you clicked": async ({ page }) => {
    await page.setViewport({ width: 1440, height: 900 });
    await searchFor(page, HARBOUR);
    const third = await page.$(".hits > li:nth-child(3)");
    await (await third.$(".hit-preview")).click();
    await page.keyboard.press("Tab");
    assert(await third.evaluate((el) => el.contains(document.activeElement)), `the next control is that of the note: ${await focused(page)}`);
  },

  "a long note is previewed up to its first section, and says when the page does not show all of it": async ({ page }) => {
    await searchFor(page, BREAKWATER);
    const first = await page.$eval("[data-hit]", (el) => ({ title: el.querySelector("h2").innerText.trim(), preview: el.querySelector(".hit-preview").innerText }));
    assert(first.title.startsWith("Breakwater") && first.preview === BREAKWATER, `the preview stops at the next heading: ${JSON.stringify(first)}`);
    await clickButton(page, "Show more");
    const open = await page.$eval("[data-hit] .base-claim", (el) => el.innerText);
    assert(open.includes("## Repairs") && open.includes("The passage goes on: this page shows its first 1,200 characters."), `the cut is named:\n${open}`);
  },

  "a replaced note names the newer one, or says that its status tells it": async ({ page }) => {
    await searchFor(page, TIDES);
    const rows = await page.$$eval("[data-hit]", (all) => all.map((el) => el.innerText));
    const old = rows.find((t) => t.startsWith("Tide tables"));
    assert(old?.includes("“Tide app” replaced it."), `the old note says what replaced it:\n${old}`);
    const board = rows.find((t) => t.startsWith("Tide board"));
    assert(board?.includes("Its status says that it was replaced."), `the note whose own status says it:\n${rows.join("\n---\n")}`);
  },

  "a question that nothing answers sends nothing, and says why": async ({ page }) => {
    await connect(page, agent("claude-code", true));
    await searchFor(page, "zebra giraffe lion savanna");
    assert((await headline(page)) === "Nothing goes to your agent", await headline(page));
    const text = await summary(page);
    assert(/The best match scored 0\.\d{3}, and a note needs 0\.66 or more\./.test(text), text);
    const group = await page.$eval("[data-group=under]", (el) => el.innerText);
    assert(/^\d+ passages scored under 0\.66, so rhebok leaves them out\./.test(group), group);
    assert(/Show the other \d+$/.test(group), `a long list starts folded:\n${group}`);
  },

  "a score just under the line is written out, and so is a fine line": async ({ page }) => {
    let [threshold, relevance] = [];
    await answerInstead(page, {
      "/api/search": changed((answer) => {
        const near = { ...answer.stages.find((s) => s.name === "fused").hits[0], relevance };
        return { ...answer, threshold, fused: [], injected: [], cut: null, stages: [{ name: "vector", hits: [near] }, { name: "fused", hits: [near] }] };
      }),
    });
    for (const [question, line, score, says, line_] of [[HARBOUR, 0.66, 0.6599, "0.659900", "0.66"], [TIDES, 0.6625, 0.6624, "0.662", "0.6625"], [PONTOON, 0.6604, 0.66038, "0.660", "0.6604"]]) {
      [threshold, relevance] = [Math.fround(line), Math.fround(score)];
      await searchFor(page, question);
      assert((await summary(page)).includes(`The best match scored ${says}, and a note needs ${line_} or more.`), await summary(page));
      const group = await page.$eval("[data-group=under]", (el) => el.innerText);
      assert(group.startsWith(`1 note scored under ${line_}, so rhebok leaves it out.`), group);
    }
  },

  "several passages of one note are counted as passages": async ({ page }) => {
    await connect(page, agent("claude-code", true));
    await answerInstead(page, {
      "/api/search": changed((answer) => {
        const [first, second, third] = answer.fused;
        const fused = [first, { ...second, doc_id: first.doc_id }, third];
        return { ...answer, fused, injected: fused.map((h) => h.chunk_id), cut: null };
      }),
    });
    await searchFor(page, HARBOUR);
    assert((await headline(page)) === "3 passages from 2 notes go to your agent", await headline(page));
  },

  "notes that scored high enough but do not go along are named, with the reason": async ({ page }) => {
    await searchFor(page, HARBOUR);
    const beyond = await page.$eval("[data-group=beyond]", (el) => el.innerText).catch(() => "no such line");
    assert(/^\d+ more (notes|passages) scored high enough, but rhebok takes 10 at most\./.test(beyond), beyond);
    await answerInstead(page, { "/api/search": changed((answer) => ({ ...answer, injected: [], cut: null })) });
    await searchFor(page, BREAKWATER);
    assert((await summary(page)).includes("The best match is longer than rhebok's limit of text for one prompt."), await summary(page));
  },

  "a note that fits only in part says so": async ({ page, sandbox }) => {
    sandbox.writeConfig("\n[hook]\nmax_tokens = 320\n");
    try {
      await reloadPage(page);
      await searchFor(page, BREAKWATER);
      const rows = await sentRows(page);
      assert(rows.at(-1).includes("Only its first part fits in the prompt."), `the last note is cut:\n${rows.at(-1)}`);
      const text = await page.$eval("[data-group=no-room]", (el) => el.innerText);
      assert(text.includes("but rhebok reached its limit of text for one prompt. You can change it in Settings, under Retrieval: “Max tokens” of the prompt hook."), text);
    } finally {
      sandbox.writeConfig();
    }
  },

  "the newest question wins, also when an older answer comes later": async ({ page }) => {
    await openTab(page, "Search");
    let holdFirst;
    const held = new Promise((resolve) => (holdFirst = resolve));
    await page.setRequestInterception(true);
    page.on("request", (request) => {
      if (request.url().includes("/api/search") && request.url().includes("zebra")) holdFirst(request);
      else request.continue();
    });
    const input = await page.waitForSelector(`input[aria-label="${FIELD}"]`);
    await input.type("zebra");
    await page.keyboard.press("Enter");
    const older = await held;
    await searchFor(page, HARBOUR);
    const rows = await sentRows(page);
    const arrived = page.waitForResponse((response) => response.url().includes("zebra"));
    await older.continue();
    await arrived;
    await new Promise((r) => setTimeout(r, 200));
    assert(rows.length > 0 && (await sentRows(page)).join() === rows.join(), `the older answer took the place of the newer one: ${await headline(page)}`);
  },

  "the numbers and the lines of the five stages are those of the answer": async ({ page }) => {
    await openTab(page, "Search");
    await page.select("select[aria-label='Quality of the search']", "4");
    const came = page.waitForResponse((response) => response.url().includes("/api/search"));
    await searchFor(page, HARBOUR);
    const answer = await (await came).json();
    const text = await summary(page);
    const [, byMeaning, byWord] = text.match(/(\d+) passages found by meaning(?:,| and) (\d+) by word/) ?? [];
    assert(Number(byMeaning) === countOf(answer, "vector") && Number(byWord) === countOf(answer, "bm25"), `the counts: ${text}`);
    await openStages(page);
    const shown = Object.fromEntries(await page.$$eval("[data-testid$=-column]", (all) => all.map((el) => [el.dataset.testid.replace("-column", ""), Number(el.querySelector("[data-count]").innerText)])));
    const right = Object.fromEntries(["vector", "bm25", "graph", "fused"].map((stage) => [stage, countOf(answer, stage)]));
    assert(JSON.stringify(shown) === JSON.stringify({ ...right, injected: answer.injected.length }), `the columns count ${JSON.stringify(shown)}, the answer has ${JSON.stringify(right)}`);
    assert((await page.$eval("[data-testid=fused-column]", (el) => el.innerText)).toLowerCase().includes("must reach 0.66"), "the line between sent and not sent is there");
    await page.$eval("[data-testid=bm25-column] .stage-name", (el) => el.click());
    assert((await page.$eval("[data-testid=bm25-column] .stage-open", (el) => el.innerText)).startsWith("Its relevance is not measured at this stage."), "a stage that measures nothing judges nothing");
  },

  "a search that runs out of time says so": async ({ page, sandbox }) => {
    sandbox.writeConfig("\n[budget_ms]\nfast = 1\nthorough = 1\n");
    const links = () => page.$eval("[data-testid=graph-column]", (el) => el.innerText);
    try {
      await reloadPage(page);
      await searchFor(page, HARBOUR);
      await waitForText(page, "This search ran out of time");
      await openStages(page);
      assert((await links()).includes("The quality “fast” does not use links."), `a quality without links blames no clock:\n${await links()}`);
      await page.select("select[aria-label='Quality of the search']", "3");
      await searchFor(page, TIDES);
      assert((await links()).includes("There was no time for it."), `a quality with links had no time for them:\n${await links()}`);
    } finally {
      sandbox.writeConfig();
    }
  },

  "the five stages stay open for the next question, mark what is sent, and lead back to the list": async ({ page, snap }) => {
    await connect(page, agent("claude-code", true));
    const came = page.waitForResponse((response) => response.url().includes("/api/search"));
    await searchFor(page, HARBOUR);
    const { injected, threshold, ...answer } = await (await came).json();
    await openStages(page);
    const column = await page.$eval("[data-testid=injected-column]", (el) => el.innerText.replace(/\n+/g, "\n"));
    assert(column.startsWith(`Sent ${injected.length}\ninjected into the prompt`), `the last column says what was sent:\n${column}`);
    assert((await headline(page)).startsWith(`${injected.length} notes`), `the headline counts the same: ${await headline(page)}`);
    for (const more of await page.$$("[data-testid=fused-column] button.folded")) await more.click();
    const marked = await page.$$eval("[data-testid=fused-column] .stage-sent", (all) => all.map((el) => el.innerText));
    const high = answer.stages.find((s) => s.name === "fused").hits.filter((h) => h.relevance >= threshold).length;
    assert(high > injected.length && marked.length === injected.length && marked.every((word) => word === "Sent"), `${high} scored high enough, ${injected.length} are sent, ${marked.length} carry the word`);
    assert((await page.$eval("[data-testid=graph-column]", (el) => el.innerText)).includes("The quality “fast” does not use links."), "a stage that did not run says so");
    await snap("stages");
    await searchFor(page, TIDES);
    await page.waitForSelector("[data-testid=fused-column]", { timeout: 5_000 });
    await clickButton(page, "Back to the list");
    assert((await page.$("[data-testid=fused-column]")) === null, "the stages are gone");
    assert((await sentRows(page)).length > 0, "the list is back");
  },

  "Search is never wider than the window": async ({ page }) => {
    const wide = [];
    for (const width of WIDTHS) {
      await page.setViewport({ width, height: 800 });
      await reloadPage(page);
      await openTab(page, "Search");
      if (await isWiderThanWindow(page)) wide.push(`the first visit at ${width}`);
      await searchFor(page, HARBOUR);
      await clickButton(page, "Show more");
      await page.waitForSelector(".hits dl", { timeout: 5_000 });
      if (await isWiderThanWindow(page)) wide.push(`the list at ${width}`);
      const right = await page.$$eval(".hits .hit-text, .hits dd", (all) => Math.max(...all.map((el) => el.getBoundingClientRect().left + el.scrollWidth)));
      if (right > width) wide.push(`the text of a note at ${width}, up to ${Math.round(right)}`);
      await openStages(page);
      if (await isWiderThanWindow(page)) wide.push(`the stages at ${width}`);
    }
    assert(wide.length === 0, `wider than the window: ${wide.join(", ")}`);
  },

  "code in a note is previewed by its words, and an opened note shows it whole": async ({ page }) => {
    const shell = { title: "Lantern shell", heading: "", excerpt: "# Lantern shell\n\n```bash\n# start the lantern pump\npump --start\n```\n" };
    const plain = { title: "Lantern plain", heading: "", excerpt: "# Lantern plain\n\n```\npump --start\npump --stop\n```\n\nRun both in the lantern room." };
    const data = { title: "Lantern data", heading: "", excerpt: "# Lantern data\n\n```\n{\n  \"pump\": \"start\"\n}\n```\n\n## Repairs\n\nThe keeper repairs it." };
    const oneLine = { title: "Lantern line", heading: "", excerpt: "# Lantern line\n\n```pump --start```\n\n## Repairs\n\nThe keeper repairs it." };
    let notes = [shell, plain, data];
    await answerInstead(page, { "/api/search": changed((answer) => ({ ...answer, fused: answer.fused.map((hit, i) => ({ ...hit, ...notes[i] })) })) });
    const previews = () => page.$$eval(".hit-preview", (all) => all.map((el) => el.innerText));
    await searchFor(page, HARBOUR);
    const [ofShell, ofPlain, ofData] = await previews();
    assert(ofShell === "start the lantern pump pump --start" && ofPlain === "pump --start pump --stop Run both in the lantern room." && ofData === '"pump": "start"', `the previews: ${JSON.stringify([ofShell, ofPlain, ofData])}`);
    await page.$$eval(".hit-more", (all) => all.slice(0, 3).forEach((more) => more.click()));
    await page.waitForFunction(() => document.querySelectorAll(".base-claim .hit-text").length === 3, { timeout: 5_000 });
    const whole = await page.$$eval(".base-claim .hit-text", (all) => all.map((el) => el.innerText.trim()));
    const starts = ["```bash\n#", "```\npump --start", "```\n{"];
    assert(starts.every((start, i) => whole[i].startsWith(start) && whole[i].split("```").length === 3), `both ends of the code are there: ${JSON.stringify(whole)}`);
    notes = [oneLine];
    await searchFor(page, TIDES);
    const [ofOneLine] = await previews();
    assert(ofOneLine.includes("pump --start") && !ofOneLine.includes("Repairs"), `the words of the next section stay out: ${ofOneLine}`);
  },

  "the facts of a note that could not be read can be asked for again, and the keyboard stays at that note": async ({ page }) => {
    let isBroken = true;
    await answerInstead(page, { "/api/document": async (real) => (isBroken ? json(null, 500) : json(await real())) });
    await searchFor(page, HARBOUR);
    const title = await page.$eval(".base-claim h2", (el) => el.innerText);
    await page.$eval(".hit-more", (el) => el.click());
    await waitForText(page, "rhebok gave no reason, only the number 500.");
    isBroken = false;
    await page.evaluate(() => [...document.querySelectorAll(".base-claim button")].find((el) => el.innerText === "Try again").focus());
    await page.keyboard.press("Enter");
    await page.waitForSelector(".base-claim .facts", { timeout: 5_000 });
    assert((await focused(page)) === title, `the keyboard is on the title of the note: ${await focused(page)}`);
  },

  "with text twice as large nothing is cut off, also in the narrowest window": async ({ page }) => {
    await page.setViewport({ width: 320, height: 700 });
    await searchFor(page, HARBOUR);
    await page.evaluate(() => { document.documentElement.style.fontSize = "200%"; });
    await page.$eval(".hit-more", (el) => el.click());
    await page.$eval(".hit-row", (el) => el.click());
    await page.waitForSelector(".base-claim dl", { timeout: 5_000 });
    await page.waitForSelector(".hit-open dl", { timeout: 5_000 });
    const cut = await page.evaluate(() => {
      const edge = document.querySelector("form[role=search]").getBoundingClientRect().right + 1;
      const texts = document.createTreeWalker(document.querySelector(".search"), NodeFilter.SHOW_TEXT);
      const out = [...document.querySelectorAll("form[role=search] > *")].filter((el) => el.getBoundingClientRect().right > edge).map((el) => el.tagName);
      while (texts.nextNode()) {
        const place = document.createRange();
        place.selectNodeContents(texts.currentNode);
        if (texts.currentNode.parentElement.checkVisibility() && !texts.currentNode.parentElement.closest("option") && place.getBoundingClientRect().right > edge) out.push(texts.currentNode.textContent);
      }
      return out;
    });
    assert(cut.length === 0, `these stand out of the page: ${JSON.stringify(cut)}`);
  },

  "with text twice as large the names of the notes can still be read": async ({ page }) => {
    await page.setViewport({ width: 390, height: 844 });
    await searchFor(page, HARBOUR);
    await page.evaluate(() => { document.documentElement.style.fontSize = "200%"; });
    const names = await page.$$eval(".hit-row > .hit-name", (all) => all.map((el) => Math.round(el.getBoundingClientRect().width)));
    assert(names.length > 0 && names.every((width) => width > 200), `the names are ${names} px wide`);
  },

  "the search row stays still, the line reaches its proof, and the stages stand side by side": async ({ page }) => {
    await page.setViewport({ width: 1280, height: 800 });
    await reloadPage(page);
    await openTab(page, "Search");
    await page.setRequestInterception(true);
    let held;
    const asked = new Promise((resolve) => (held = resolve));
    page.on("request", (request) => (request.url().includes("/api/search") ? held(request) : request.continue()));
    const fieldWidth = () => page.$eval(`input[aria-label="${FIELD}"]`, (el) => el.getBoundingClientRect().width);
    const before = await fieldWidth();
    await page.type(`input[aria-label="${FIELD}"]`, HARBOUR);
    await page.keyboard.press("Enter");
    const request = await asked;
    await waitForText(page, "Searching…");
    assert((await fieldWidth()) === before, `the field moves during a search: ${before} to ${await fieldWidth()}`);
    await request.continue();
    await page.waitForSelector("[data-testid=search-summary]");
    for (const width of [1280, 2560]) {
      await page.setViewport({ width, height: 800 });
      const gaps = await page.$$eval(".hits .base-pair", (pairs) => pairs.map((pair) => {
        const line = pair.querySelector(".base-lead").getBoundingClientRect();
        const claim = pair.querySelector(".base-claim").getBoundingClientRect();
        return Math.round(claim.right - line.right);
      }));
      assert(gaps.every((gap) => gap <= 0), `a line stops before its proof at ${width}: ${gaps}`);
    }
    await page.setViewport({ width: 1280, height: 800 });
    await openStages(page);
    const tops = await page.$$eval("[data-testid$=-column]", (all) => all.map((el) => Math.round(el.getBoundingClientRect().top)));
    assert(new Set(tops).size === 1, `the five stages start at one height: ${tops}`);
  },

  "a line follows a short title, none follows a long one, and it never runs through a title": async ({ page }) => {
    await page.setViewport({ width: 1440, height: 900 });
    await searchFor(page, PONTOON);
    const first = await page.$eval("[data-hit] h2", (el) => ({ title: el.innerText.trim(), line: el.querySelector(".base-lead") !== null }));
    assert(first.title.startsWith(LONG_TITLE) && !first.line, `a long title has no line: ${JSON.stringify(first)}`);
    await answerInstead(page, { "/api/search": changed((answer) => ({ ...answer, fused: answer.fused.map((h) => ({ ...h, title: "سجل الميناء والسفينة", heading: "" })) })) });
    await searchFor(page, HARBOUR);
    const [words, line] = await page.$eval("[data-hit] h2", (el) => [el.querySelector("bdi"), el.querySelector(".base-lead")].map((part) => part.getBoundingClientRect()).map(({ left, right }) => ({ left, right })));
    assert(line.left >= words.right, `the line starts after a title that is read from the right: ${JSON.stringify({ words, line })}`);
  },

  "a search that the server refuses is reported, and the next one works": async ({ page }) => {
    await openTab(page, "Search");
    await page.setRequestInterception(true);
    let refuse = true;
    page.on("request", (request) => {
      if (!request.url().includes("/api/search") || !refuse) return request.continue();
      refuse = false;
      return request.respond({ status: 500, contentType: "application/json", body: "{}" });
    });
    const input = await page.waitForSelector(`input[aria-label="${FIELD}"]`);
    await input.type(HARBOUR);
    await page.keyboard.press("Enter");
    await page.waitForSelector("[role=alert]", { timeout: 5_000 });
    assert((await page.$eval("[role=alert]", (el) => el.innerText)).startsWith("The search did not run"), "the failure is named");
    assert((await page.$("[data-testid=search-summary]")) === null, "an older answer does not stand under it");
    await page.keyboard.press("Enter");
    await page.waitForSelector("[data-testid=search-summary]", { timeout: 15_000 });
    assert((await page.$("[role=alert]")) === null, "the failure is gone");
  },

  "what an answer leaves out is announced, with the command that helps": async ({ page }) => {
    let reason = "the pack is old";
    await answerInstead(page, { "/api/search": changed((answer) => ({ ...answer, degraded: true, memory_unavailable: reason })) });
    const announced = () => page.$$eval("[role=status]", (all) => all.map((el) => el.innerText).join("\n"));
    await searchFor(page, HARBOUR);
    assert((await announced()).includes("This search ran out of time") && (await announced()).includes("rhebok memory rebuild"), await announced());
    reason = "a newer rhebok than this one wrote the index, so rebuilding it will not help; `rhebok restart` restarts the dashboard";
    await searchFor(page, TIDES);
    await waitForText(page, "A newer rhebok wrote them");
    assert((await announced()).includes("Run rhebok restart.") && !(await announced()).includes("rhebok memory rebuild"), await announced());
  },

  "a search without the embedding model says so, and opens the setting": async ({ page, sandbox }) => {
    sandbox.ollama.close();
    await openTab(page, "Search");
    const input = await page.waitForSelector(`input[aria-label="${FIELD}"]`);
    await input.type("a question that no answer is kept for");
    await page.keyboard.press("Enter");
    await waitForText(page, "The embedding model is not available", 30_000);
    await clickButton(page, "Open Settings");
    await waitForText(page, "Test connection");
    assert(await page.evaluate(() => document.querySelector("main").contains(document.activeElement)), "the keyboard is on the new page");
  },
};
