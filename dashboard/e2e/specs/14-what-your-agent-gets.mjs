import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { assert, clickButton, openStages, openTab, reloadPage, searchFor, waitForText } from "../helpers.mjs";
import {
  agent, answerInstead, connect, CRANE, FIELD, HARBOUR, headline, indexHarbour, openSection, saveSettings, sentRows, summary, TIDES, typeInto, waitForSummary, withAgents,
} from "../harbour.mjs";

export const fresh = true;
export const allowErrors = [/status of 500/, /status of 503/];

const BUOY = "the green buoy marks the rock before the east pier";
const HORN = "the fog horn on the south pier sounds twice every minute";
const ONLY_OF_THE_PROJECT = "In the folder of a project, your agent gets only the notes of that project, and the memories that apply there.";
const QUALITY = "select[aria-label='Quality of the search']";

const claude = agent("claude-code", true);
const codex = agent("codex", true);
const hermes = agent("hermes", true);
const cursor = agent("cursor", false);
const desktop = agent("claude-desktop", false);

const GETS_NOTES = [
  { agents: [claude] },
  { agents: [cursor, codex] },
  { injector: "off", agents: [claude, codex] },
  { injector: "command", agents: [claude, hermes] },
];

const NEEDS_REPAIR = "The connection to your agent needs repair, so notes may not reach it. You can repair it in Integrations.";

const GETS_NOTHING = [
  { agents: [], why: "No agent is connected yet. You can connect one in Integrations." },
  { agents: [agent("codex", true, "broken"), agent("cursor", false, "not_connected")], why: NEEDS_REPAIR },
  { agents: [cursor, agent("codex", true, "stale")], why: NEEDS_REPAIR },
  { agents: [agent("cursor", false, "broken")], why: NEEDS_REPAIR },
  { agents: [cursor, desktop], why: "Your agent asks rhebok by itself when it needs notes, so rhebok adds nothing to its prompts." },
  { injector: "off", agents: [claude, hermes], why: "Adding notes to prompts is switched off. You can change it in Settings, under Retrieval." },
  { injector: "command", agents: [hermes], why: "Your agent gets no notes with “Who adds context” as it is set. You can change it in Settings, under Retrieval." },
];

const named = ({ injector, agents }) => `${agents.map((a) => `${a.id} ${a.status.state}`).join(" and ") || "nobody"}, injector ${injector ?? "mod"}`;

const footer = (page) => page.$$eval(".counts", (all) => all.map((el) => el.innerText).join(" "));

const answersOf = (page) => {
  const asked = [];
  page.on("response", (response) => response.url().includes("/api/search") && asked.push(response.url()));
  return asked;
};

export const tests = {
  "each mix of agents and settings gets its own answer": async ({ page, sandbox }) => {
    await indexHarbour(sandbox);
    let agents = [];
    await answerInstead(page, { "/api/agents": withAgents(() => agents) });
    await reloadPage(page);
    await searchFor(page, HARBOUR);
    const comeBackWith = async (mix) => {
      agents = mix.agents;
      sandbox.writeConfig(mix.injector ? `\n[prehook]\ninjector = "${mix.injector}"\n` : "");
      await openTab(page, "Memories");
      await openTab(page, "Search");
    };
    try {
      for (const [i, mix] of GETS_NOTHING.entries()) {
        await comeBackWith(mix);
        await waitForSummary(page, mix.why).catch((e) => { throw new Error(`${named(mix)}: ${e.message}`); });
        assert(/^\d+ notes would go to your agent$/.test(await headline(page)), `${named(mix)}: ${await headline(page)}`);
        const taking = GETS_NOTES[i % GETS_NOTES.length];
        await comeBackWith(taking);
        await waitForSummary(page, "notes go to your agent").catch((e) => { throw new Error(`${named(taking)}: ${e.message}`); });
      }
    } finally {
      sandbox.writeConfig();
    }
  },

  "as long as the agents are not known, the page does not say that notes go": async ({ page }) => {
    await page.setRequestInterception(true);
    let held;
    const asked = new Promise((resolve) => (held = resolve));
    page.on("request", (request) => (request.url().endsWith("/api/agents") ? held(request) : request.continue()));
    await openTab(page, "Search");
    const request = await asked;
    await searchFor(page, HARBOUR);
    const state = () => page.$eval("[data-testid=search-summary] [role=status]", (el) => ({ busy: el.getAttribute("aria-busy"), words: el.innerText.replace(/\n+/g, "\n") }));
    const before = await state();
    assert(/^\d+ notes would go to your agent\n\d+ passages found/.test(before.words) && before.busy === "true", `before: ${JSON.stringify(before)}`);
    await request.respond({ status: 200, contentType: "application/json", body: JSON.stringify({ agents: [claude], snippets: { mcp_json: "", codex_toml: "" } }) });
    await waitForSummary(page, "notes go to your agent");
    assert((await state()).busy === "false", "a screen reader hears the answer once it is complete");
  },

  "when the agents or the counts cannot be read, the page says no more than it knows": async ({ page }) => {
    await answerInstead(page, { "/api/agents": async () => ({ status: 500 }), "/api/stats": async () => ({ status: 500 }) });
    await reloadPage(page);
    const failed = page.waitForResponse((response) => response.url().endsWith("/api/agents"));
    await openTab(page, "Search");
    await failed;
    await searchFor(page, HARBOUR);
    assert(/^\d+ notes would go to your agent\n\d+ passages found/.test(await summary(page)), await summary(page));
    const shown = await page.$eval(QUALITY, (el) => el.selectedOptions[0].textContent);
    assert(shown === "Quality: as in Settings", `the field names no quality that it does not know: ${shown}`);
    await openStages(page);
    const links = await page.$eval("[data-testid=graph-column]", (el) => el.innerText);
    assert(links.includes("This quality does not use it."), `nor do the stages:\n${links}`);
  },

  "a question of three words says that the agent gets nothing for it": async ({ page }) => {
    await connect(page, claude);
    await searchFor(page, "at the quay");
    const text = await summary(page);
    assert(/^\d+ notes? fits? what you typed\n/.test(text), text);
    assert(text.includes("Your agent gets notes only with a prompt of 4 words or more. Ask a longer question to see what it gets."), text);
    await openStages(page);
    const column = await page.$eval("[data-testid=injected-column]", (el) => el.innerText.replace(/\n+/g, "\n"));
    assert(/^Chosen \d+\nwhat a prompt would get/.test(column), `the last column does not say that they were sent:\n${column}`);
    const marks = await page.$$eval("[data-testid=fused-column] .stage-sent", (all) => all.map((el) => el.innerText));
    assert(marks.length > 0 && marks.every((mark) => mark === "Chosen"), `nor do the cards: ${marks}`);
  },

  "without an agent, a short question names the agent as the reason": async ({ page }) => {
    await connect(page);
    await searchFor(page, "at the quay");
    const text = await summary(page);
    assert(text.includes("No agent is connected yet.") && !text.includes("Ask a longer question"), text);
  },

  "another quality than the one of the agent says so": async ({ page }) => {
    await connect(page, claude);
    await page.select(QUALITY, "0");
    await searchFor(page, HARBOUR);
    const text = await summary(page);
    assert(text.includes("would go to your agent") && text.includes("Your agent searches at the quality “fast”, so it can get other notes."), text);
  },

  "the quality of the settings is used until you choose another one": async ({ page, sandbox }) => {
    sandbox.writeConfig("\n[hook]\nquality = 3\n");
    try {
      await connect(page, claude);
      const quality = () => page.$eval(QUALITY, (el) => el.value);
      const names = await page.$$eval(`${QUALITY} option`, (all) => all.map((el) => el.textContent));
      assert(names.length === 5 && names.every((name) => /^Quality: \S/.test(name)), `each choice says what it is about: ${names}`);
      const asked = answersOf(page);
      await searchFor(page, HARBOUR);
      assert(!asked[0].includes("tier=") && (await quality()) === "3", `the server takes the quality of the settings: ${asked[0]}, shown ${await quality()}`);
      await page.select(QUALITY, "1");
      await searchFor(page, HARBOUR);
      await waitForSummary(page, "Your agent searches at the quality “thorough”");
      assert(asked.at(-1).includes("tier=1"), `the choice goes along: ${asked.at(-1)}`);
      await openTab(page, "Memories");
      await openTab(page, "Search");
      assert((await quality()) === "1", `the choice stays: ${await quality()}`);
    } finally {
      sandbox.writeConfig();
    }
  },

  "the folder of a project gets other notes, and the page says so": async ({ page, sandbox }) => {
    sandbox.writeConfig(`\n[projects.harbour]\nroots = ["${sandbox.corpus}"]\n`);
    try {
      await connect(page, claude);
      await searchFor(page, HARBOUR);
      const text = await summary(page);
      assert(/^\d+ notes go to your agent\n/.test(text) && text.includes(ONLY_OF_THE_PROJECT), text);
    } finally {
      sandbox.writeConfig();
    }
  },

  "a project that a repository describes counts as soon as you trust it": async ({ page, sandbox }) => {
    const folder = join(sandbox.home, "boats", ".rhebok");
    const file = join(folder, "project.toml");
    mkdirSync(folder, { recursive: true });
    writeFileSync(file, 'name = "boats"\n');
    await connect(page, claude);
    await searchFor(page, HARBOUR);
    assert(!(await summary(page)).includes(ONLY_OF_THE_PROJECT), `nobody trusts the project yet: ${await summary(page)}`);
    await sandbox.run("project", "trust", join(sandbox.home, "boats"));
    try {
      await openTab(page, "Memories");
      await openTab(page, "Search");
      await waitForSummary(page, ONLY_OF_THE_PROJECT);
    } finally {
      writeFileSync(file, 'name = "not trusted any more"\n');
    }
  },

  "a quality above the highest in config.toml is shown as the highest": async ({ page, sandbox }) => {
    sandbox.writeConfig("\n[hook]\nquality = 9\n");
    try {
      await connect(page, claude);
      const shown = await page.$eval(QUALITY, (el) => el.selectedOptions[0].textContent);
      assert(shown === "Quality: exhaustive", `the search runs at the highest quality, the page says ${shown}`);
      await page.select(QUALITY, "1");
      await searchFor(page, HARBOUR);
      await waitForSummary(page, "Your agent searches at the quality “exhaustive”");
    } finally {
      sandbox.writeConfig();
    }
  },

  "a saved setting asks the last question again": async ({ page, sandbox }) => {
    sandbox.writeConfig();
    await connect(page, claude);
    await searchFor(page, HARBOUR);
    const before = await headline(page);
    await openSection(page, "Retrieval");
    await typeInto(page, "hook.max_tokens", "200");
    await saveSettings(page);
    await openTab(page, "Search");
    try {
      await page.waitForSelector("[data-group=no-room]", { timeout: 10_000 }).catch(() => {
        throw new Error(`the notes for which there is no room any more are not named: ${before}`);
      });
      await waitForSummary(page, " to your agent");
      const now = await headline(page);
      assert(parseInt(now, 10) < parseInt(before, 10), `fewer notes fit in the smaller prompt: ${before}, then ${now}`);
    } finally {
      sandbox.writeConfig();
    }
  },

  "after a change the page asks the newest question again, also one that was refused or is on its way": async ({ page, sandbox }) => {
    sandbox.writeConfig();
    await connect(page, claude);
    let harbour = "refuse";
    let release;
    const held = new Promise((resolve) => (release = resolve));
    await answerInstead(page, {
      "/api/search": async (real, request) => {
        const isHarbour = request.url().includes("pilot");
        const how = isHarbour ? harbour : "answer";
        if (how === "refuse") return { status: 503, contentType: "application/json", body: JSON.stringify({ error: "The index is busy" }) };
        if (how === "hold") await held;
        return { status: 200, contentType: "application/json", body: JSON.stringify(await real()) };
      },
    });
    const first = async () => (await sentRows(page))[0] ?? "";
    const change = async (tokens) => {
      await openSection(page, "Retrieval");
      await typeInto(page, "hook.max_tokens", tokens);
      await saveSettings(page);
      await openTab(page, "Search");
      await page.waitForFunction(() => document.querySelector("[data-hit]")?.innerText.startsWith("Harbour log"), { timeout: 10_000 }).catch(async () => {
        throw new Error(`the answer is not the one to the newest question: ${await first()}`);
      });
    };
    try {
      await searchFor(page, TIDES);
      assert((await first()).startsWith("Tide"), `the first answer: ${await first()}`);
      const field = await page.$(`input[aria-label="${FIELD}"]`);
      const askForTheHarbour = async () => {
        await field.click({ count: 3 });
        await field.type(HARBOUR);
        await page.keyboard.press("Enter");
      };
      await askForTheHarbour();
      await waitForText(page, "The search did not run", 15_000);
      harbour = "answer";
      await change("1200");
      await searchFor(page, TIDES);
      harbour = "hold";
      await askForTheHarbour();
      await waitForText(page, "Searching…");
      harbour = "answer";
      await change("1300");
      release();
      await new Promise((r) => setTimeout(r, 300));
      assert((await first()).startsWith("Harbour log"), `the older request changes nothing: ${await first()}`);
    } finally {
      release();
      sandbox.writeConfig();
    }
  },

  "an agent that you connect in Integrations is known on Search": async ({ page, sandbox }) => {
    sandbox.pretendInstalled(".codex");
    sandbox.placeBinary();
    await reloadPage(page);
    await searchFor(page, HARBOUR);
    await waitForSummary(page, "No agent is connected yet.");
    await openTab(page, "Integrations");
    await clickButton(page, "Connect", "data-agent='codex'");
    await page.waitForSelector("[data-agent=codex] [data-state=connected]", { timeout: 20_000 });
    await page.setRequestInterception(true);
    let held;
    const asked = new Promise((resolve) => (held = resolve));
    page.on("request", (request) => (request.url().endsWith("/api/agents") ? held(request) : request.continue()));
    await openTab(page, "Search");
    const request = await asked;
    assert(!(await summary(page)).includes("No agent is connected yet."), `what was true before is not said any more:\n${await summary(page)}`);
    await request.continue();
    await waitForSummary(page, "notes go to your agent");
  },

  "a note that an index run finds comes into the answer": async ({ page, sandbox }) => {
    await searchFor(page, BUOY);
    assert(!(await sentRows(page)).some((row) => row.startsWith("Green buoy")), "nothing is known of the buoy yet");
    writeFileSync(join(sandbox.corpus, "green-buoy.md"), `# Green buoy\n\n${BUOY}.\n`);
    await openTab(page, "Health");
    await clickButton(page, "Index now");
    await waitForText(page, `${sandbox.corpusDocuments()} notes with`, 30_000);
    await openTab(page, "Search");
    await page.waitForFunction(() => document.querySelector("[data-hit]")?.innerText.startsWith("Green buoy"), { timeout: 10_000 }).catch(async () => {
      throw new Error(`the new note is not in the answer:\n${(await sentRows(page)).join("\n---\n")}`);
    });
  },

  "Health shows the new counts as soon as they are there, and an old message never stands beside a later run": async ({ page }) => {
    const answer = (status, body) => ({ status, contentType: "application/json", body: JSON.stringify(body) });
    const busy = (pid, docs_done) => ({ phase: "embed", pct: docs_done * 10, docs_done, docs_total: 10, chunks: 9, bytes_done: 1, bytes_total: 10, elapsed_s: 1, eta_s: 60, pid });
    const run = { pid: 5001, reindex: false, finished: false, ok: null, code: null, log: "db.log" };
    let progress = { idle: true };
    let counted = 0;
    page.on("request", (request) => { counted += request.url().endsWith("/api/stats") ? 1 : 0; });
    await answerInstead(page, {
      "/api/index": async (_, request) => (request.method() === "POST" ? answer(202, { started: true, pid: run.pid, reindex: false }) : answer(200, { run })),
      "/api/progress": async () => answer(200, progress),
    });
    await reloadPage(page);
    await openTab(page, "Health");
    const panel = () => page.$eval("[data-testid=index-panel]", (el) => el.innerText);
    const waitForCounts = async (after) => {
      for (let i = 0; i < 50 && counted === after; i++) await new Promise((r) => setTimeout(r, 100));
      assert(counted > after, "the counts are asked for again");
    };
    await clickButton(page, "Index now");
    progress = busy(run.pid, 1);
    await waitForText(page, "1 of 10 files");
    let before = counted;
    progress = { idle: true };
    for (let i = 0; i < 2; i++) {
      await waitForCounts(before);
      before = counted;
    }
    assert((await panel()).includes("Indexing…"), `the run itself is not finished: ${await panel()}`);
    Object.assign(run, { finished: true, ok: true, code: 0 });
    await waitForText(page, "Index finished");
    progress = busy(5002, 2);
    await waitForText(page, "2 of 10 files");
    assert(!(await panel()).includes("Index finished"), `two opposite things: ${await panel()}`);
    before = counted;
    progress = { idle: true };
    await waitForCounts(before);
    await clickButton(page, "Index now");
    await waitForText(page, "Index finished");
  },

  "Health follows an index run that another process takes over": async ({ page }) => {
    const run = { pid: 4001, reindex: false, finished: false, ok: null, code: null, log: "db.log" };
    let asked = 0;
    const answer = (status, body) => ({ status, contentType: "application/json", body: JSON.stringify(body) });
    await answerInstead(page, {
      "/api/index": async (_, request) => {
        if (request.method() === "POST") return answer(202, { started: true, pid: run.pid, reindex: false });
        asked += 1;
        return answer(200, { run: asked < 3 ? run : { ...run, pid: 4002, ...(asked > 4 ? { finished: true, ok: true, code: 0 } : {}) } });
      },
    });
    await reloadPage(page);
    await openTab(page, "Health");
    await clickButton(page, "Index now");
    await waitForText(page, "Indexing…");
    await waitForText(page, "Index finished", 10_000);
    await clickButton(page, "Index now");
  },

  "a memory that you write or delete changes the answer and the counts": async ({ page }) => {
    await reloadPage(page);
    await waitForText(page, ", and 1 saved memory");
    assert(/^\d+ notes with \d+ passages, and 1 saved memory$/.test((await footer(page)).trim()), `the counts: ${await footer(page)}`);
    await searchFor(page, HORN);
    assert(!(await sentRows(page)).some((row) => row.includes("fog horn")), "nothing is known of the horn yet");
    await openTab(page, "Memories");
    await clickButton(page, "New memory");
    await page.type(".memory-editor textarea", HORN);
    await clickButton(page, "Save");
    await waitForText(page, ", and 2 saved memories", 30_000);
    await openTab(page, "Search");
    await page.waitForFunction(() => document.querySelector("[data-hit]")?.innerText.includes("fog horn"), { timeout: 10_000 }).catch(async () => {
      throw new Error(`the new memory is not in the answer:\n${(await sentRows(page)).join("\n---\n")}`);
    });
    assert((await page.$eval(`input[aria-label="${FIELD}"]`, (el) => el.value)) === HORN, "the question is still there");
    await openTab(page, "Memories");
    await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => b.innerText.includes("the fog horn")).click());
    await clickButton(page, "Delete");
    await clickButton(page, "Delete it");
    await waitForText(page, ", and 1 saved memory", 30_000);
    await openTab(page, "Search");
    await page.waitForFunction(() => ![...document.querySelectorAll("[data-hit]")].some((el) => el.innerText.includes("fog horn")), { timeout: 10_000 }).catch(() => {
      throw new Error("the deleted memory is still in the answer");
    });
  },

  "without vectors the page says what still gets a score": async ({ page, sandbox }) => {
    await sandbox.run("index", "--reindex", "--no-embed");
    await connect(page, claude);
    await searchFor(page, CRANE);
    const [first] = await sentRows(page);
    assert(first?.startsWith("The crane"), `the saved memory still goes:\n${first}`);
    const text = await page.$eval("main .tab:not([hidden])", (el) => el.innerText);
    for (const words of [
      "Search by meaning is not ready",
      "Until it is filled, rhebok can score only your saved memories, so it leaves out every other note that it finds by word.",
      "no score yet, so rhebok leaves",
    ]) assert(text.includes(words), `“${words}” is missing:\n${text}`);
    assert((await page.$("[data-group=under]")) === null, "a note without a score is not among those that scored too low");
    await searchFor(page, HARBOUR);
    assert(/^Nothing goes to your agent\n.*The best match scored 0\.\d+, and a note needs 0\.66 or more\. Some of them have no score yet\./s.test(await summary(page)), await summary(page));
    const { memories } = await (await fetch(`${sandbox.url}/api/memories`)).json();
    for (const { id } of memories) await sandbox.run("memory", "forget", id);
    await searchFor(page, HARBOUR);
    assert(/^Nothing goes to your agent\n.*None of them has a score yet\./s.test(await summary(page)), await summary(page));
    await openStages(page);
    assert((await page.$eval("[data-testid=vector-column]", (el) => el.innerText)).includes("This part of the index is still empty."), "the stage says why it is empty");
    await clickButton(page, "Back to the list");
    await searchFor(page, "zebra giraffe lion savanna");
    assert(/^Nothing goes to your agent\nNothing was found, in \d+ ms\. No note matches this question\./.test(await summary(page)), await summary(page));
    await sandbox.run("index", "--backfill");
    await reloadPage(page);
    await searchFor(page, HARBOUR);
    assert(!(await page.evaluate(() => document.body.innerText)).includes("Search by meaning is not ready"), "the notice goes once the vectors are there");
    assert((await sentRows(page)).length === 6, "and the notes are sent again");
  },
};
