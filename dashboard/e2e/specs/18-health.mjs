import { assert, clickButton, openTab, waitForText } from "../helpers.mjs";
import { focused } from "../harbour.mjs";
import { claude } from "../coding-agents.mjs";
import { assertPlain } from "../measure.mjs";
import { ROOT, INSTALL, WORDS, EMBED, VERSION, INDEX, FINDS, SKIPPED, json, passes, fails, ALL_FINE, ALL_BROKEN, LOCAL, ANSWERS, REFUSES, PROCESS, install, version, NEWER, updating, stats, MEASURED, skip, LOCKED, SKIPPED_FILES, run, text, title, isOff, has, lacks, openHealth, waitForTitle, pressKey, waitForSetting } from "../health-states.mjs";

export const fresh = true;
export const allowErrors = [/status of 4\d\d/, /status of 5\d\d/];

export const tests = {
  "the title is the answer: rhebok works": async ({ page }) => {
    await openHealth(page, { "/api/stats": stats(MEASURED) });
    await waitForTitle(page, "rhebok works");
    assert((await text(page, WORDS)) === "All 7 checks are fine.", await text(page, WORDS));
    assert((await page.$("[data-testid=install-card]")) === null, "there is nothing to repair");
    await clickButton(page, "Show the 6 other checks that are fine");
    for (const words of ["Installed program", "rhebok in your terminal", "Plugin files", "Settings file", `${ROOT}/binary`]) await has(page, "[data-testid=fine-checks]", words);
    await assertPlain(page, "Health when rhebok works");
    await clickButton(page, "Hide the 6 other checks that are fine");
    await lacks(page, "[data-testid=fine-checks]", "Installed program");
  },

  "while the checks run, the title does not say that all is well": async ({ page }) => {
    let answerNow;
    const held = new Promise((resolve) => (answerNow = resolve));
    await openHealth(page, { "/api/embed/test": async () => { await held; return json(ANSWERS); } }, true);
    await page.waitForSelector(EMBED);
    await has(page, EMBED, "Testing");
    await assertPlain(page, "Health while the checks run", { widths: [390, 1400] });
    answerNow();
    await waitForTitle(page, "rhebok works");
  },

  "each check that fails says what is wrong and how to repair it": async ({ page }) => {
    const errors = [{ path: "hook.threshold", message: "must be between 0 and 1", line: 12 }, { path: "", message: "expected `=`", line: null }];
    await openHealth(page, { "/api/install": install(ALL_BROKEN, { errors }), "/api/embed/test": REFUSES, "/api/version": version(NEWER) });
    await waitForTitle(page, "8 things need your attention");
    assert((await text(page, WORDS)) === "Something is wrong with the installed program, rhebok in your terminal, the plugin files and 5 more.", await text(page, WORDS));
    const rows = await page.$$eval("[data-testid=install-card] .rows > li", (all) => all.map((el) => el.innerText.replace(/\s+/g, " ")));
    assert(rows.length === 8, `every thing has a row: ${rows.length}`);
    const [program, terminal, plugin, place, , threshold, file, embeddings] = rows;
    assert(program.startsWith("Needs repair Installed program") && program.includes("another copy") && program.includes(INSTALL), program);
    assert(terminal.includes("The command above repairs this too."), terminal);
    assert(plugin.includes("Connect Claude Code") && place.includes("The button above repairs this too."), `${plugin}\n${place}`);
    assert(threshold.includes("Settings file, line 12") && threshold.includes("hook.threshold is not right: must be between 0 and 1"), threshold);
    assert(file.includes("rhebok cannot read config.toml"), file);
    assert(embeddings.startsWith("No answer Embeddings") && embeddings.includes(REFUSES.error), embeddings);
    assert((await page.$$eval("main .tab:not([hidden]) .base-button-main", (all) => all.length)) === 1, "one main button");
    await assertPlain(page, "Health with all that can be wrong");
    await clickButton(page, `Copy the command that repairs “Installed program”`, "data-check='binary'");
    await page.waitForFunction(() => /Copied\.|The browser refused/.test(document.querySelector("[data-check=binary]").innerText));
    await clickButton(page, "Open hook.threshold in Settings");
    await waitForSetting(page, "field-hook-threshold");
  },

  "without Claude Code the page says what to do by hand": async ({ page }) => {
    await openHealth(page, { "/api/install": install([passes("binary"), passes("plugin"), fails("claude", "Claude Code was not found on PATH", { kind: "manual", text: "install Claude Code (https://claude.com/claude-code), then connect it here" }), passes("path")]) });
    await waitForTitle(page, "1 thing needs your attention");
    assert((await text(page, WORDS)) === "Something is wrong with Claude Code.", await text(page, WORDS));
    await has(page, "[data-check=claude]", "Install Claude Code (https://claude.com/claude-code), then connect it here.");
    await assertPlain(page, "Health without Claude Code", { widths: [320, 1400] });
  },

  "Connect repairs what it can, and says what it wrote": async ({ page }) => {
    let checks = ALL_BROKEN;
    let answer = json({ error: "`settings.json` is not valid JSON", unparseable: true }, 409);
    await openHealth(page, { "/api/install": async () => json(install(checks)), "/api/agents/connect": async () => answer });
    await waitForTitle(page, "5 things need your attention");
    await pressKey(page, "Connect Claude Code");
    await waitForText(page, "rhebok could not connect Claude Code");
    await has(page, "[role=alert] [data-testid=agent-error]", "settings.json is not valid JSON");
    await has(page, "[data-testid=agent-error]", "Nothing was written: the file is exactly as it was. Correct it by hand, then try again.");
    assert((await text(page, "[data-testid=agent-error] code")) === "settings.json", "what is a name in the error looks like one");
    assert((await focused(page)) === "Connect Claude Code", `the keyboard stays: ${await focused(page)}`);
    await assertPlain(page, "a connection that is refused", { widths: [320, 1400] });
    checks = ALL_FINE;
    answer = json({ agent: claude, change: { files: [`${ROOT}/plugin`], backups: ["/Users/anna/.claude/settings.json.rhebok-bak"], notes: ["restart Claude Code, or run `/hooks`"] } });
    await pressKey(page, "Connect Claude Code");
    await waitForTitle(page, "rhebok works");
    for (const words of ["rhebok connected Claude Code", "Files written", `${ROOT}/plugin`, "settings.json.rhebok-bak", "Restart Claude Code, or run /hooks"]) await has(page, "[role=status] [data-testid=agent-change]", words);
    assert((await focused(page)) === "rhebok works", `the keyboard is at the answer: ${await focused(page)}`);
    await assertPlain(page, "a connection that is made", { widths: [320, 1400] });
    await clickButton(page, "Close this message");
    assert((await page.$("[data-testid=agent-change]")) === null, "the message is gone");
  },

  "a connection that changes nothing says so": async ({ page }) => {
    await openHealth(page, { "/api/install": install(ALL_BROKEN), "/api/agents/connect": async () => json({ agent: claude, change: { files: [], backups: [], notes: [] } }) });
    await clickButton(page, "Connect Claude Code");
    await waitForText(page, "Claude Code was connected already, so nothing changed");
  },

  "embeddings that do not answer are the first thing to repair, and can be tested again": async ({ page }) => {
    let answer = json(REFUSES);
    await openHealth(page, { "/api/embed/test": async () => answer });
    await waitForTitle(page, "1 thing needs your attention");
    assert((await text(page, WORDS)) === "Something is wrong with the embeddings.", await text(page, WORDS));
    await has(page, `[data-testid=install-card] ${EMBED}`, "No answer");
    await assertPlain(page, "Health when the embeddings do not answer");
    await pressKey(page, "Test again if the embeddings answer");
    await page.waitForFunction((s) => document.querySelector(s).innerText.includes("The last test failed"), {}, EMBED);
    assert((await focused(page)).startsWith("Test again"), `the keyboard stays: ${await focused(page)}`);
    answer = json({ error: "the endpoint has no address" }, 500);
    await pressKey(page, "Test again if the embeddings answer");
    await waitForText(page, "The last test failed: the endpoint has no address");
    answer = json(ANSWERS);
    await pressKey(page, "Test again if the embeddings answer");
    await waitForTitle(page, "rhebok works");
    await has(page, `[data-testid=fine-checks] ${EMBED}`, "The last test took 42 ms, and the model answered with 1024 dimensions.");
    assert((await focused(page)).startsWith("Test again"), `the keyboard goes with the row: ${await focused(page)}`);
  },

  "embeddings that do not answer lead to Settings": async ({ page }) => {
    await openHealth(page, { "/api/embed/test": REFUSES });
    await clickButton(page, "Change it in Settings");
    await page.waitForFunction(() => document.querySelector("[data-testid=settings] h2")?.innerText === "Embedding", { timeout: 10_000 });
  },

  "embeddings of another server and of this computer say where they come from": async ({ page }) => {
    await openHealth(page, { "/api/install": install(ALL_FINE, { embed: { backend: "remote", url: null, model: null } }) });
    await page.waitForSelector(EMBED);
    await has(page, EMBED, "Another server makes them at an address that is not set, but no model is set.");
    let local = PROCESS;
    await openHealth(page, { "/api/install": install(ALL_FINE, { embed: LOCAL }), "/api/embed/local": async () => json(local) });
    await waitForTitle(page, "rhebok works");
    await has(page, EMBED, "It makes them on this computer, with the model embeddinggemma-2.");
    await has(page, "[data-testid=embed-process]", "Embed process: process 77, 412 MB, idle 1 min.");
    await assertPlain(page, "embeddings on this computer", { widths: [320, 1400] });
    local = { ...PROCESS, server: null, runtime: null, files: "missing", process: "process not running — it cannot start until the model files are in place" };
    await clickButton(page, "Test again if the embeddings answer");
    await waitForTitle(page, "1 thing needs your attention");
    await has(page, EMBED, "Needs repair");
    await has(page, "[data-testid=embed-process]", "ONNX Runtime is missing too: brew install onnxruntime");
  },

  "Check again asks everything once more": async ({ page }) => {
    let checks = ALL_FINE;
    let tests = 0;
    await openHealth(page, { "/api/install": async () => json(install(checks)), "/api/embed/test": async () => { tests += 1; return json(ANSWERS); } });
    await waitForTitle(page, "rhebok works");
    const before = tests;
    checks = [...ALL_FINE.slice(0, 4), ALL_BROKEN[4]];
    await pressKey(page, "Check again");
    await waitForTitle(page, "1 thing needs your attention");
    await waitForText(page, "Something is wrong with rhebok in your terminal.");
    assert(tests === before + 1, `the embeddings are tested again: ${tests}`);
    assert((await focused(page)) === "Check again", `the keyboard stays: ${await focused(page)}`);
  },

  "checks that cannot run say so, and can be tried again": async ({ page }) => {
    let answer = json({}, 500);
    await openHealth(page, { "/api/install": async () => answer });
    await waitForTitle(page, "The checks could not run");
    await has(page, "main .tab:not([hidden]) [role=alert]", "rhebok could not read the checks");
    await assertPlain(page, "Health without its checks", { widths: [320, 1400] });
    answer = json(install());
    await pressKey(page, "Try again");
    await waitForTitle(page, "rhebok works");
    assert((await focused(page)) === "rhebok works", `the keyboard is at the answer: ${await focused(page)}`);
  },

  "when what is indexed cannot be read, the checks and the version still stand there": async ({ page }) => {
    let answer = json({ error: "the index was made by a newer rhebok", stable: true }, 500);
    await openHealth(page, { "/api/stats": async () => answer });
    await waitForTitle(page, "1 thing needs your attention");
    await waitForText(page, "the index was made by a newer rhebok");
    await page.waitForSelector(VERSION);
    assert((await page.$(INDEX)) === null, "nothing is said about what is indexed");
    await assertPlain(page, "Health without its numbers", { widths: [320, 1400] });
    answer = json(stats());
    await clickButton(page, "Try again");
    await page.waitForSelector(INDEX);
    await waitForTitle(page, "rhebok works");
  },

  "the version says what you have, what is newest, and when that was checked": async ({ page }) => {
    let now = version();
    let refreshed = 0;
    const seen = async (words) => {
      await page.waitForFunction((s, w) => document.querySelector(s)?.innerText.replace(/\s+/g, " ").includes(w), { timeout: 10_000 }, VERSION, words).catch(async () => {
        throw new Error(`“${words}” does not come:\n${await text(page, VERSION)}`);
      });
    };
    await openHealth(page, { "/api/version": async (_, request) => { refreshed += request.url().includes("refresh=1") ? 1 : 0; return json(now); } });
    await seen("You have rhebok 0.4.0, the newest version. Checked 2 hours ago. The folder of rhebok is " + ROOT);
    now = version({ checked_at: null, latest: null });
    await seen("You have rhebok 0.4.0. rhebok has not looked for a newer version yet.");
    now = version({ no_release: true, latest: null });
    await seen("You have rhebok 0.4.0. No version is published yet. Checked 2 hours ago.");
    now = version({ error: "GitHub answered 403" });
    await seen("rhebok could not look for a newer version GitHub answered 403");
    await seen("rhebok last tried to look for a newer version 2 hours ago.");
    await assertPlain(page, "a version that could not be checked", { widths: [320, 1400] });
    now = version(NEWER);
    await pressKey(page, "Check again for a newer version");
    await seen("rhebok 0.5.0 is out. You have 0.4.0. What is new in 0.5.0");
    assert(refreshed === 1, `GitHub is asked once: ${refreshed}`);
    assert((await page.$eval(`${VERSION} a`, (el) => el.href)) === NEWER.url, "the link goes to the notes of the release");
    assert((await focused(page)).startsWith("Check again"), `the keyboard stays: ${await focused(page)}`);
  },

  "a check for a newer version that fails says so": async ({ page }) => {
    await openHealth(page, { "/api/version": async (_, request) => (request.url().includes("refresh=1") ? json({}, 500) : json(version())) });
    await clickButton(page, "Check again for a newer version");
    await waitForText(page, "rhebok could not look for a newer version");
    await has(page, `${VERSION} [role=alert]`, "rhebok gave no reason, only the number 500.");
  },

  "an update shows each step, and then asks for a restart": async ({ page }) => {
    let now = version(NEWER);
    let answer = json({ error: "an update is already running" }, 409);
    await openHealth(page, { "/api/version": async () => json(now), "/api/update": async () => { now = answer.status === 200 ? version({ ...NEWER, update: updating() }) : now; return answer; } });
    await clickButton(page, "Update");
    await waitForText(page, "The update did not start");
    await has(page, `${VERSION} [role=alert]`, "an update is already running");
    answer = json({});
    await pressKey(page, "Update");
    await page.waitForSelector("[role=status] [data-testid=update-running]");
    await has(page, VERSION, "Updating to 0.5.0 rhebok downloads it. rhebok-0.5.0.tar.gz");
    await lacks(page, VERSION, "Restart");
    await assertPlain(page, "an update that is going on", { widths: [320, 1400] });
    now = version({ ...NEWER, update: updating({ phase: "failed", message: "the checksum is wrong", done: true, ok: false }) });
    await waitForText(page, "The update failed");
    for (const words of ["the checksum is wrong", "You still have 0.4.0.", "Update", "Restart"]) await has(page, VERSION, words);
    await assertPlain(page, "an update that failed", { widths: [320, 1400] });
    now = version({ update: updating({ phase: "done", message: "", done: true, ok: true }) });
    await waitForText(page, "rhebok is updated to 0.5.0");
    await has(page, VERSION, "Restart this dashboard, so that it uses the new version. Restart Claude Code too.");
    await lacks(page, VERSION, "Check again");
    await assertPlain(page, "an update that is done", { widths: [320, 1400] });
  },

  "during an index run nothing can be updated, and a restart is a question": async ({ page }) => {
    let asked = 0;
    await openHealth(page, { "/api/progress": run(), "/api/version": version(NEWER), "/api/restart": async () => { asked += 1; return json({ error: "the installed program is missing" }, 500); } });
    await waitForText(page, "An index run is going on. You can update when it is finished.");
    assert(await isOff(page, "Update"), "Update is off");
    await pressKey(page, "Restart");
    await waitForText(page, "Stop the index run and restart?");
    assert((await focused(page)) === "Keep it running", `the keyboard is on the safe answer: ${await focused(page)}`);
    await assertPlain(page, "the question before a restart");
    await page.keyboard.press("Enter");
    assert((await focused(page)) === "Restart" && asked === 0, `and back where it was: ${await focused(page)}`);
    await page.keyboard.press("Enter");
    await clickButton(page, "Stop it and restart");
    await waitForText(page, "The dashboard did not restart");
    await has(page, `${VERSION} [role=alert]`, "the installed program is missing");
    assert(asked === 1, `the restart is asked for once: ${asked}`);
  },

  "while the dashboard restarts the page says that it loads again": async ({ page }) => {
    await openHealth(page, { "/api/restart": async () => json({ started: true, pid: 2, dashboard_pid: 1 }) });
    await pressKey(page, "Restart");
    await waitForText(page, "This page loads again when the new dashboard answers.");
    assert((await isOff(page, "Restarting…")) && (await isOff(page, "Check again for a newer version")), "the buttons are off");
    await assertPlain(page, "a restart that is going on", { widths: [320, 1400] });
    await page.evaluate((later) => { const now = Date.now; Date.now = () => now() + later; }, 60_000);
    await waitForText(page, "The old one still answers.");
    await has(page, `${VERSION} [role=alert]`, "The dashboard did not restart");
    await has(page, `${VERSION} [role=alert]`, "rhebok restart");
    assert(!(await isOff(page, "Restart")) && (await focused(page)) === "Restart", `the keyboard stays: ${await focused(page)}`);
    await assertPlain(page, "a dashboard that did not restart", { widths: [320, 1400] });
  },

  "what is indexed: notes, passages, where they come from and the model": async ({ page }) => {
    await openHealth(page);
    await page.waitForSelector(INDEX);
    await has(page, INDEX, "786 notes and 498 past sessions with 9,120 passages, about 7 each");
    const from = await page.$$eval(`${INDEX} [aria-label="What they come from"] li`, (all) => all.map((el) => el.innerText.trim()));
    assert(from.join("; ") === "712 Markdown files; 401 sessions with Claude Code; 97 sessions with Codex; 61 PDFs; 13 web pages", from.join("; "));
    await has(page, INDEX, "The model that reads them is qwen3-embedding:0.6b.");
    await openHealth(page, { "/api/stats": stats({ documents: 1, chunks: 1, by_source: { transcript: 1 }, sessions_by_agent: { codex: 1 }, model: null, memory: {} }) });
    await page.waitForSelector(INDEX);
    await has(page, INDEX, "1 past session with 1 passage It comes from 1 session with Codex. No model has read it yet.");
    await has(page, "[data-testid=memory-panel]", "Nothing is saved yet.");
    await assertPlain(page, "Health with almost nothing indexed", { widths: [320, 1400] });
  },

  "an index run shows how far it is, and what became of it": async ({ page }) => {
    let progress = { idle: true };
    let started = json({ pid: 9, reindex: false }, 202);
    let state = null;
    const start = () => {
      if (started.status === 202) state = { pid: 9, reindex: false, finished: false, ok: null, code: null, log: "/tmp/index.log" };
      return started;
    };
    await openHealth(page, { "/api/progress": async () => json(state ? progress : { idle: true }), "/api/index": async (_, request) => (request.method() === "POST" ? start() : json({ run: state })) });
    progress = run();
    await pressKey(page, "Index now");
    await waitForText(page, "40%, 512 of 1,284 files, about 2 minutes left");
    assert(await isOff(page, "Indexing…"), "Index now is off during a run");
    assert((await page.$eval(`${INDEX} [role=progressbar]`, (el) => el.getAttribute("aria-valuenow"))) === "40", "the bar says how far it is");
    await assertPlain(page, "an index run");
    progress = { idle: true };
    state = { ...state, finished: true, ok: false, code: 1 };
    await waitForText(page, "The index is not up to date");
    await has(page, INDEX, "rhebok index stopped with the error code 1. What it wrote is in /tmp/index.log");
    assert((await focused(page)) === "Index now", `the keyboard stays: ${await focused(page)}`);
    await assertPlain(page, "an index run that failed", { widths: [320, 1400] });
    started = json({ error: "an index is already running" }, 409);
    await clickButton(page, "Index now");
    await waitForText(page, "An index is already running. Wait until that one is finished, then try again.");
  },

  "scanned PDFs wait, are read, and are indexed": async ({ page }) => {
    let progress = { idle: true };
    await openHealth(page, { "/api/progress": async () => json(progress), "/api/stats": stats({ ocr_pending: ["/a.pdf", "/b.pdf"] }) });
    await page.waitForSelector("[data-testid=ocr-queue]");
    await has(page, "[data-testid=ocr-queue]", "2 scanned PDFs wait for text recognition (OCR). The next index run reads them.");
    await has(page, "[data-testid=ocr-pending]", "2 scanned PDFs wait for text recognition (OCR), so they are not in this list.");
    progress = run({ phase: "ocr_recognize", docs_done: 0, docs_total: 2 });
    await waitForText(page, "rhebok starts to read 2 scanned PDFs");
    progress = run({ phase: "ocr_recognize", docs_done: 1, docs_total: 2 });
    await waitForText(page, "1 of 2 scanned PDFs read, about 2 minutes left");
    await assertPlain(page, "scanned PDFs that are read", { widths: [320, 1400] });
    progress = run({ phase: "ocr_index", docs_done: 2, docs_total: 2 });
    await waitForText(page, "2 of 2 scanned PDFs indexed, about 2 minutes left");
    assert((await page.$("[data-testid=index-progress]")) === null, "one bar, not two");
  },

  "the memories are counted by kind": async ({ page }) => {
    await openHealth(page);
    await page.waitForSelector("[data-testid=memory-panel]");
    await has(page, "[data-testid=memory-panel]", "56 memories Lessons 14 Facts 1 Past sessions 41");
    await clickButton(page, "Open Memories");
    await waitForTitle(page, "Memories");
  },

  "nothing measured: the page gives the command": async ({ page }) => {
    await openHealth(page);
    await page.waitForSelector(FINDS);
    await has(page, FINDS, "Nothing is measured yet.");
    await clickButton(page, "Copy the command that measures");
    await has(page, FINDS, "It adds only notes with a relevance of 0.66 or more.");
    await clickButton(page, "Change the relevance that a note needs");
    await waitForSetting(page, "field-hook-threshold");
  },

  "a quality can be chosen, compared, and changed in Settings": async ({ page }) => {
    await openHealth(page, { "/api/stats": stats({ ...MEASURED, documents: 1300 }) });
    await page.waitForSelector(FINDS);
    await has(page, FINDS, "Measured 3 days ago with 60 test questions.");
    await has(page, "[data-testid=bench-stale]", "1,284 notes and past sessions then, 1,300 now.");
    const row = (tier) => text(page, `[data-tier=${tier}]`);
    assert((await row("fast")).endsWith("fast for your prompts 90% 38 ms 90 ms"), await row("fast"));
    assert((await row("thorough")).endsWith("thorough for the search tool 93% 120 ms 310 ms"), await row("thorough"));
    const detail = (words) => has(page, "[data-testid=tier-detail]", words);
    await detail("For 90 of every 100 test questions that have an answer, the right note was among the first five. Half of the searches took at most 38 ms, and 95% took at most 90 ms.");
    await lacks(page, "[data-testid=tier-detail]", "Change the quality for your prompts");
    await assertPlain(page, "the measurements");
    await page.focus("[data-tier=thorough] button");
    await page.keyboard.press("Enter");
    await detail("Compared with “fast”, the quality for your prompts, it finds the right note for 3 more of every 100 questions, and a usual search takes 82 ms longer.");
    await lacks(page, "[data-testid=tier-detail]", "Change the quality for the search tool");
    assert((await page.$eval("[data-tier=thorough] button", (el) => el.getAttribute("aria-pressed"))) === "true", "the button says that it is chosen");
    await page.click("[data-tier=instant] td:nth-child(2)");
    await detail("it finds the right note for 20 fewer of every 100 questions, and a usual search takes 17 ms less.");
    await page.click("[data-tier=balanced] button");
    await detail("it finds the right note as often, and a usual search takes as long.");
    await clickButton(page, "Change the quality for the search tool");
    await waitForSetting(page, "field-mcp-quality");
    await has(page, "[data-testid=settings]", "What your agent gets when it asks rhebok itself, with the search tool rhebok_search_knowledge.");
    await openTab(page, "Health");
    await clickButton(page, "Change the quality for your prompts");
    await waitForSetting(page, "field-hook-quality");
    await has(page, "[data-testid=settings]", "What rhebok adds to your prompts by itself, before your agent reads them.");
  },

  "nothing skipped is said in one line": async ({ page }) => {
    await openHealth(page);
    await page.waitForSelector(SKIPPED);
    assert((await text(page, SKIPPED)) === "What was skipped The last index run read every file that it found.", await text(page, SKIPPED));
    await openHealth(page, { "/api/stats": stats({ skipped_ignored: 3 }) });
    await page.waitForSelector(SKIPPED);
    await has(page, SKIPPED, "The last index run read every file that it found and that is not on your ignore list. Your ignore list hides 3 more.");
    await clickButton(page, "Open the ignore list");
    await waitForSetting(page, "field-ignore");
  },

  "each skipped file has its reason, and the filter finds it": async ({ page }) => {
    await openHealth(page, { "/api/stats": stats({ skipped: SKIPPED_FILES }) });
    await page.waitForSelector(SKIPPED);
    const groups = await page.$$eval("[data-skip-group]", (all) => all.map((el) => el.dataset.skipGroup));
    assert(groups.join() === "unreadable,failed,scanned,ocr_empty,settling,empty", `what can be repaired comes first: ${groups}`);
    await clickButton(page, "Show 1 file: Could not be read");
    await has(page, "[data-skip-group=unreadable]", "~/notes/locked.md PermissionDenied, system error 13");
    await page.click("[data-skip-group=unreadable] .health-open");
    await has(page, "[data-skip-group=unreadable]", "Path /Users/anna/notes/locked.md Reason Permission denied (os error 13)");
    await clickButton(page, "Copy the path of ~/notes/locked.md");
    await clickButton(page, "Show 1 file: Scanned PDFs");
    await clickButton(page, "Show 1 file: No text found in the scans");
    await page.click("[data-skip-group=ocr_empty] .health-open");
    await has(page, "[data-skip-group=ocr_empty]", "rhebok did not write down a reason.");
    await clickButton(page, "Show 60 files: Empty sessions");
    const files = () => page.$$eval("[data-skip-group=empty] .health-file", (all) => all.length);
    assert((await files()) === 50, `at first fifty: ${await files()}`);
    await has(page, "[data-skip-group=empty]", "session-0.jsonl Session in work-harbour");
    await assertPlain(page, "the skipped files", { widths: [320, 768, 1400] });
    await pressKey(page, "Show all 60 files: Empty sessions");
    assert((await files()) === 60, `and then all: ${await files()}`);
    assert((await focused(page)).startsWith("Empty sessions"), `the keyboard stays in the group: ${await focused(page)}`);
    await clickButton(page, "Hide 60 files: Empty sessions");
    await page.type(`${SKIPPED} input[type=search]`, "PERMISSIONdenied");
    assert((await page.$$eval("[data-skip-group]", (all) => all.length)) === 1, "only the file with that error is left");
    await has(page, "[data-skip-group=unreadable]", "~/notes/locked.md");
    await page.type(`${SKIPPED} input[type=search]`, "x");
    await waitForText(page, "No skipped file has “PERMISSIONdeniedx” in its path, its reason or its error.");
    await page.$eval(`${SKIPPED} input[type=search]`, (el) => el.select());
    await page.keyboard.press("Backspace");
    await clickButton(page, "Settings for OCR", "data-skip-group='scanned'");
    await waitForSetting(page, "field-pdf-ocr");
  },

  "a file, a folder or a group can go on the ignore list": async ({ page, sandbox }) => {
    let preview = { error: null, matches: 1, of: 65, sample: [] };
    let shown = SKIPPED_FILES;
    await openHealth(page, { "/api/stats": async () => json(stats({ skipped: shown, skipped_ignored: SKIPPED_FILES.length - shown.length })), "/api/ignore/preview": async () => json(preview) });
    await page.waitForSelector(SKIPPED);
    await clickButton(page, "Show 1 file: Could not be read");
    await pressKey(page, "Ignore ~/notes/locked.md");
    const field = "input[aria-label='Name, path or pattern to ignore']";
    const pattern = () => page.$eval(field, (el) => el.value);
    assert((await pattern()) === "~/notes/locked.md", await pattern());
    assert(await page.evaluate(() => document.activeElement.type === "radio"), "the keyboard is in the editor");
    await waitForText(page, "This hides 1 of the 65 skipped files listed here.");
    await assertPlain(page, "the editor of the ignore list", { widths: [320, 768, 1400] });
    await page.keyboard.press("ArrowDown");
    assert((await pattern()) === "~/notes", await pattern());
    preview = { error: "a relative path is not a name", matches: 0, of: 65, sample: [] };
    await page.type(field, "x");
    await waitForText(page, "a relative path is not a name");
    assert(await isOff(page, "Add to the ignore list"), "what is refused cannot be added");
    await pressKey(page, "Cancel");
    assert((await focused(page)).startsWith("Ignore"), `the keyboard is back: ${await focused(page)}`);
    preview = { error: null, matches: 60, of: 65, sample: [] };
    await clickButton(page, "Ignore all 60: Empty sessions");
    assert((await pattern()) === "~/.claude/projects/-Users-anna-work-harbour", await pattern());
    await waitForText(page, "This hides 60 of the 65 skipped files listed here.");
    shown = SKIPPED_FILES.slice(0, 4);
    await pressKey(page, "Add to the ignore list");
    await page.waitForSelector("[role=status] [data-testid=ignore-added]");
    await has(page, "[data-testid=ignore-added]", "~/.claude/projects/-Users-anna-work-harbour is on it now.");
    await page.waitForFunction(() => !document.querySelector("[data-skip-group=empty]"));
    assert(await page.evaluate(() => document.querySelector("main .tab:not([hidden])").contains(document.activeElement)), "the keyboard is still on the page");
    const { effective } = await (await fetch(`${sandbox.url}/api/config`)).json();
    assert(effective.ignore.includes("~/.claude/projects/-Users-anna-work-harbour"), `it is in config.toml: ${effective.ignore}`);
    await assertPlain(page, "a longer ignore list", { widths: [320, 1400] });
    await clickButton(page, "Close this message");
    assert((await page.$("[data-testid=ignore-added]")) === null, "the message is gone");
  },

  "an ignore list that cannot be written says why": async ({ page }) => {
    await openHealth(page, { "/api/stats": stats({ skipped: [LOCKED] }), "/api/config": async (real, request) => (request.method() === "POST" ? json({ error: "invalid", errors: [{ path: "ignore", message: "The file is read-only.", line: null }] }, 422) : json(await real())) });
    await clickButton(page, "Ignore it: Could not be read");
    await clickButton(page, "Add to the ignore list");
    await waitForText(page, "The ignore list is not changed");
    await has(page, "[data-testid=ignore-editor] [role=alert]", "The file is read-only.");
  },
};
