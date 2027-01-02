import { assert, clickButton, openTab, reloadPage, waitForText } from "../helpers.mjs";
import { answerInstead, focused, json, openSection, typeInto } from "../harbour.mjs";
import { agents, claude, goToAgents, openSetup } from "../coding-agents.mjs";
import { ALL_BROKEN, ALL_FINE, install, run, stats } from "../health-states.mjs";
import { assertPlain } from "../measure.mjs";

export const fresh = true;
export const allowErrors = [/status of 409/];

const EMPTY = stats({ documents: 0, chunks: 0, by_source: {}, sessions_by_agent: {}, model: null, memory: {} });
const PAGE = "main .tab:not([hidden])";

const shown = (page) => page.$eval(PAGE, (el) => el.innerText.replace(/\s+/g, " "));

function anIndexRun() {
  const now = { run: null, progress: { idle: true } };
  now.answers = {
    "/api/index": async (_, request) => {
      if (request.method() !== "POST") return json({ run: now.run });
      now.run = { pid: 9, reindex: false, finished: false, ok: null, code: null, log: "/tmp/index.log" };
      now.progress = run();
      return json({ pid: 9, reindex: false }, 202);
    },
    "/api/progress": async () => json(now.progress),
  };
  now.end = () => {
    now.progress = { idle: true };
    now.run = { ...now.run, finished: true, ok: true, code: 0 };
  };
  return now;
}

async function skipTheSetup(page) {
  await page.evaluate(() => window.localStorage.setItem("rhebok.setup.dismissed", "1"));
  await reloadPage(page);
}

export const tests = {
  "after a setup that was skipped during its index run, every page knows of the run and of its end": async ({ page }) => {
    const index = anIndexRun();
    let counts = EMPTY;
    await openSetup(page, { ...index.answers, "/api/agents": agents([]), "/api/stats": async () => json(counts) });
    await goToAgents(page);
    await clickButton(page, "Continue");
    await waitForText(page, "40%, 512 of 1,284 files");
    await clickButton(page, "Skip setup");
    await waitForText(page, "rhebok reads your notes now");
    assert((await shown(page)).includes("40%, 512 of 1,284 files"), await shown(page));
    assert(!(await shown(page)).includes("Open guided setup"), "nobody needs the setup while its run goes on");
    await assertPlain(page, "an empty graph during an index run", { widths: [390, 1400] });
    await openTab(page, "Health");
    await waitForText(page, "Indexing…");
    counts = stats();
    index.end();
    await waitForText(page, "Index finished");
    await waitForText(page, "past sessions");
    await openTab(page, "Graph");
    await page.waitForFunction((s) => !document.querySelector(s).innerText.includes("rhebok reads your notes now"), { timeout: 10_000 }, PAGE);
  },

  "a run that Health starts is known in Settings, and a run from the terminal too": async ({ page }) => {
    const index = anIndexRun();
    await answerInstead(page, { ...index.answers, "/api/stats": async () => json(stats()) });
    await skipTheSetup(page);
    await openTab(page, "Health");
    await clickButton(page, "Index now");
    await waitForText(page, "40%, 512 of 1,284 files");
    await openSection(page, "Sources");
    await waitForText(page, "Indexing…");
    assert((await shown(page)).includes("40%, 512 of 1,284 files, about 2 minutes left"), await shown(page));
    index.end();
    await waitForText(page, "Index finished");
    index.progress = run({ pid: 31, docs_done: 600 });
    await waitForText(page, "600 of 1,284 files");
    assert(!(await shown(page)).includes("Index finished"), "the message of the run before is gone");
    index.progress = { idle: true };
    await page.waitForFunction((s) => document.querySelector(s).innerText.includes("Index now"), { timeout: 10_000 }, PAGE);
  },

  "a setup that meets another index run waits for its end, and then reads the new folders": async ({ page }) => {
    const index = anIndexRun();
    let posts = 0;
    const start = index.answers["/api/index"];
    index.progress = run({ pid: 31, docs_done: 600 });
    await openSetup(page, {
      ...index.answers,
      "/api/index": async (real, request) => {
        if (request.method() === "POST") posts += 1;
        return start(real, request);
      },
      "/api/stats": async () => json(EMPTY),
    });
    await goToAgents(page);
    await clickButton(page, "Continue");
    await waitForText(page, "Another index run is going on. When it ends, rhebok reads your folders.");
    await waitForText(page, "600 of 1,284 files");
    await assertPlain(page, "a setup that waits for another index run");
    assert(posts === 0, "nothing is asked for while the other run goes on");
    index.progress = { idle: true };
    await waitForText(page, "512 of 1,284 files");
    assert(posts === 1 && !(await shown(page)).includes("Another index run"), `asked ${posts} times: ${await shown(page)}`);
    index.end();
    await waitForText(page, "rhebok found no notes");
    assert(posts === 1, `asked ${posts} times`);
  },

  "a setup that finds nothing to read says so, and leads back to the folders": async ({ page }) => {
    const index = anIndexRun();
    await openSetup(page, { ...index.answers, "/api/stats": async () => json(EMPTY) });
    await goToAgents(page);
    await clickButton(page, "Continue");
    await waitForText(page, "40%, 512 of 1,284 files");
    index.end();
    await waitForText(page, "rhebok found no notes");
    await assertPlain(page, "a setup without notes");
    await clickButton(page, "Pick a folder");
    await waitForText(page, "Folder to index");
    assert((await focused(page)).endsWith("Pick folders"), await focused(page));
  },

  "the guided setup keeps what you did not save on other pages": async ({ page }) => {
    await answerInstead(page, { "/api/stats": async () => json(EMPTY), "/api/index": undefined, "/api/progress": undefined });
    await skipTheSetup(page);
    await openTab(page, "Memories");
    await clickButton(page, "New memory");
    await page.type(".memory-editor textarea", "A long text that I have typed.");
    await openSection(page, "Retrieval");
    await typeInto(page, "hook.max_tokens", "900");
    await page.waitForSelector("[data-testid=save-bar]");
    await openTab(page, "Graph");
    await clickButton(page, "Open guided setup");
    await page.waitForSelector("[data-testid=onboarding]");
    assert((await page.$$eval("main .tab", (all) => all.filter((el) => el.checkVisibility()).length)) === 1, "only the setup is on the screen");
    await clickButton(page, "Skip setup");
    await openTab(page, "Settings");
    assert(await page.$eval("[data-testid=save-bar]", (el) => el.innerText.includes("1 unsaved change")), "the change waits in Settings");
    await openTab(page, "Memories");
    assert((await page.$eval(".memory-editor textarea", (el) => el.value)) === "A long text that I have typed.", "the text waits in Memories");
  },

  "Settings shows what changed in the file while you were away, and keeps what you did not save": async ({ page, sandbox }) => {
    await skipTheSetup(page);
    await openSection(page, "Sources");
    const list = () => page.$eval("[data-path=ignore]", (el) => el.innerText);
    assert(!(await list()).includes("rejected"), await list());
    await openSection(page, "Retrieval");
    await typeInto(page, "hook.max_tokens", "900");
    await openTab(page, "Health");
    sandbox.changeConfig((before) => `ignore = ["rejected"]\n${before}`);
    await openSection(page, "Sources");
    await page.waitForFunction(() => document.querySelector("[data-path=ignore]").innerText.includes("rejected"), { timeout: 10_000 });
    assert(await page.$eval("[data-testid=save-bar]", (el) => el.innerText.includes("1 unsaved change") && !el.innerText.includes("changed outside")), "the change that waits has nothing to do with it");
    await openTab(page, "Health");
    sandbox.changeConfig((before) => `${before}\n[hook]\nmax_tokens = 700\n`);
    await openTab(page, "Settings");
    await waitForText(page, "config.toml was changed outside this page");
    await clickButton(page, "Keep my changes");
    await page.waitForFunction(() => !document.body.innerText.includes("changed outside this page"), { timeout: 10_000 });
    await openSection(page, "Retrieval");
    assert((await page.$eval("input[name='hook.max_tokens']", (el) => el.value)) === "900", "your number stays");
  },

  "Integrations shows what Health connected": async ({ page }) => {
    let state = "not_connected";
    await answerInstead(page, {
      "/api/agents": async () => json({ agents: [{ ...claude, status: { state } }], snippets: { mcp_json: "", codex_toml: "" } }),
      "/api/agents/connect": async () => {
        state = "connected";
        return json({ agent: { ...claude, status: { state } }, change: { files: [], backups: [], notes: [] } });
      },
      "/api/install": async () => json(install(state === "connected" ? ALL_FINE : ALL_BROKEN)),
    });
    await skipTheSetup(page);
    await openTab(page, "Integrations");
    await waitForText(page, "Not connected");
    await openTab(page, "Health");
    await clickButton(page, "Connect Claude Code");
    await waitForText(page, "Claude Code");
    await openTab(page, "Integrations");
    await page.waitForFunction(() => document.querySelector("[data-agent=claude-code] [data-testid=agent-status]")?.dataset.state === "connected", { timeout: 10_000 });
  },

  "a connection that failed is no news any more when Health made it": async ({ page }) => {
    let isConnected = false;
    let isRefused = true;
    const agent = () => ({ ...claude, status: { state: isConnected ? "connected" : "not_connected" } });
    await answerInstead(page, {
      "/api/agents": async () => json({ agents: [agent()], snippets: {} }),
      "/api/install": async () => json(install(isConnected ? ALL_FINE : ALL_BROKEN)),
      "/api/agents/connect": async () => {
        if (isRefused) return json({ error: "Quit Claude Code first" }, 409);
        isConnected = true;
        return json({ agent: agent(), change: { files: [], backups: [], notes: [] } });
      },
    });
    await skipTheSetup(page);
    await openTab(page, "Integrations");
    await clickButton(page, "Connect", "data-agent='claude-code'");
    await waitForText(page, "rhebok could not connect Claude Code");
    await clickButton(page, "Close this message");
    await page.waitForFunction((s) => !document.querySelector(s).innerText.includes("could not connect"), { timeout: 10_000 }, PAGE);
    await clickButton(page, "Connect", "data-agent='claude-code'");
    await waitForText(page, "rhebok could not connect Claude Code");
    isRefused = false;
    await openTab(page, "Health");
    await clickButton(page, "Connect Claude Code");
    await page.waitForFunction((s) => document.querySelector(`${s} h1`).innerText === "rhebok works", { timeout: 10_000 }, PAGE);
    await openTab(page, "Integrations");
    await page.waitForFunction((s) => document.querySelector(`${s} [data-agent=claude-code]`)?.innerText.includes("Disconnect"), { timeout: 10_000 }, PAGE);
    assert(!(await shown(page)).includes("could not connect"), await shown(page));
  },

  "a memory that an agent saves is in the list when you come back": async ({ page, sandbox }) => {
    await skipTheSetup(page);
    await openTab(page, "Memories");
    await waitForText(page, "New memory");
    await openTab(page, "Health");
    await sandbox.run("memory", "add", "--kind", "fact", "--title", "The ferry", "The ferry to the island sails at eight.");
    await openTab(page, "Memories");
    await waitForText(page, "The ferry to the island sails at eight.");
  },
};
