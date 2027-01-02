import { assert, clickButton, openTab, reloadPage, waitForText } from "../helpers.mjs";
import { SNIPPETS, UNREADABLE, json, claude, codex, gemini, hermes, cursor, desktop, EVERY, agents, now, text, card, button, openWith, press, openSetup, typeFolder, goToAgents } from "../coding-agents.mjs";
import { answerInstead, changed, focused } from "../harbour.mjs";
import { assertPlain } from "../measure.mjs";

export const fresh = true;
export const allowErrors = [/status of 409/, /status of 422/, /status of 500/];

export const tests = {
  "each agent says its state in a word, and what it gets in sentences": async ({ page }) => {
    await openWith(page, EVERY);
    const states = await page.$$eval("[data-testid=agent-status]", (all) => all.map((el) => [el.dataset.state, el.querySelector(".base-status").dataset.status, el.innerText.trim()].join()));
    assert(states.join(" | ") === "connected,done,Connected | not_connected,ready,Not connected | broken,failed,Broken | stale,review,Needs repair", states.join(" | "));
    const first = await card(page, "claude-code");
    assert(first.startsWith("Claude Code\n1.2.3\nConnected\nWhat it gets\nIt can search your notes.\nrhebok adds notes to its prompts.\nIt gets your lessons when a session starts.\nConfig file\n/home/.claude-code/config.toml"), first);
    assert((await card(page, "codex")).includes("What it gets when it is connected\n"), await card(page, "codex"));
    assert((await card(page, "gemini")).includes("What is wrong: /home/.gemini/settings.json cannot be read as JSON: expected , at line 3\nWhat it gets when it is repaired\n"), await card(page, "gemini"));
    assert((await page.$$eval("main .tab:not([hidden]) .base-button-main", (all) => all.map((el) => el.ariaLabel))).join() === "Repair Gemini CLI", "one main button, on what needs a person first");
    await assertPlain(page, "agents in every state");
  },

  "what connecting writes is said once, beside the first agent that can be connected": async ({ page }) => {
    await openWith(page, EVERY);
    const said = await page.$$eval("[data-agent]", (all) => all.filter((el) => el.innerText.includes(".rhebok-bak")).map((el) => el.dataset.agent));
    assert(said.join() === "codex", `said at: ${said}`);
    assert((await card(page, "hermes")).includes("rhebok-plugin-backups"), await card(page, "hermes"));
  },

  "an agent that is not here says what it would get, and where to find it": async ({ page }) => {
    await openWith(page, EVERY);
    assert((await text(page, "[data-missing=cursor]")).startsWith("Cursor\nrhebok would let it search your notes.\nGet Cursor"), await text(page, "[data-missing=cursor]"));
    assert((await text(page, "[data-missing=claude-desktop]")).includes("rhebok would let it search your notes, add notes to its prompts and give it your lessons when a session starts."), await text(page, "[data-missing=claude-desktop]"));
    assert((await page.$eval("[data-missing=cursor] a", (el) => el.href)) === "https://cursor.example/", "the link goes to the page of the agent");
  },

  "without an agent on this computer the page leads to the texts to copy": async ({ page }) => {
    await openWith(page, [cursor]);
    await waitForText(page, "No coding agent was found on this computer");
    await assertPlain(page, "no agent on this computer");
    await page.evaluate(() => Object.defineProperty(navigator, "clipboard", { value: { writeText: async (words) => { window.copied = words; } } }));
    await clickButton(page, "Copy the JSON text");
    await waitForText(page, "Copied.");
    assert((await page.evaluate(() => window.copied)) === SNIPPETS.mcp_json, "the JSON text is copied");
    await page.evaluate(() => (navigator.clipboard.writeText = () => Promise.reject(new Error("no"))));
    await clickButton(page, "Copy the TOML text");
    await waitForText(page, "The browser refused. Select the text and copy it.");
    const frame = await page.$eval("[data-testid=other-mcp] pre", (el) => ({ scrolls: el.scrollWidth > el.clientWidth, key: el.tabIndex, name: el.ariaLabel }));
    assert(frame.scrolls && frame.key === 0 && frame.name === "The JSON text", JSON.stringify(frame));
  },

  "the sessions of an agent say whether they are indexed, and lead to Settings": async ({ page }) => {
    const settings = { index_transcripts: true, index_codex_sessions: false };
    await openWith(page, [claude, codex], {
      "/api/config": changed((config) => ({ ...config, effective: { ...config.effective, ...settings } })),
      "/api/stats": changed((stats) => ({ ...stats, sessions_by_agent: { "claude-code": 1204, codex: 3 } })),
    });
    await page.waitForSelector("[data-testid=sessions-line]");
    const line = (id) => text(page, `[data-agent=${id}] [data-testid=sessions-line]`);
    assert((await line("claude-code")).startsWith("rhebok indexes them. In the index: 1,204 sessions.\nindex_transcripts = true"), await line("claude-code"));
    assert((await line("codex")).startsWith("rhebok does not index them.\nindex_codex_sessions = false"), await line("codex"));
    await press(page, "[data-agent=codex] [data-testid=sessions-line] button");
    await page.waitForFunction(() => document.querySelector("[data-testid=settings]")?.innerText.includes("Sources"));
    await page.waitForFunction(() => document.activeElement.name === "index_codex_sessions" || document.activeElement.closest("[data-path=index_codex_sessions]"), { timeout: 5_000 });
  },

  "an agent that gets no notes, because of a setting, does not say that it gets them": async ({ page }) => {
    await openWith(page, [claude], { "/api/config": changed((config) => ({ ...config, effective: { ...config.effective, prehook: { injector: "off" } } })) });
    await waitForText(page, "rhebok adds no notes to its prompts, as “Who adds context” is set.");
    assert(!(await card(page, "claude-code")).includes("rhebok adds notes to its prompts."), await card(page, "claude-code"));
  },

  "settings that were known stay when a later reading fails": async ({ page }) => {
    let isLost = false;
    let failures = 0;
    const off = changed((config) => ({ ...config, effective: { ...config.effective, prehook: { injector: "off" } } }));
    await openWith(page, [claude, cursor], { "/api/config": async (real) => (isLost ? ((failures += 1), json({ error: "no config" }, 500)) : off(real)) });
    await waitForText(page, "rhebok adds no notes to its prompts, as “Who adds context” is set.");
    const before = await card(page, "claude-code");
    isLost = true;
    await openTab(page, "Memories");
    await openTab(page, "Integrations");
    await page.waitForNetworkIdle({ idleTime: 300 });
    assert(failures > 0, "the settings were read again");
    assert((await card(page, "claude-code")) === before, await card(page, "claude-code"));
    assert(!(await page.$eval(".integrations", (el) => el.innerText)).includes("rhebok could not read your settings"), "what stands here is still what is set");
  },

  "settings that were never read promise no notes, and Look again reads them": async ({ page }) => {
    let isLost = true;
    await openWith(page, [claude, desktop], { "/api/config": async (real) => (isLost ? json({ error: "no config" }, 500) : json(await real())) });
    await waitForText(page, "rhebok could not read your settings");
    assert((await text(page, "[role=alert] .base-notice")).endsWith("What an agent gets can be different from what you see here. rhebok gave no reason, only the number 500."), await text(page, "[role=alert] .base-notice"));
    assert((await card(page, "claude-code")).includes("\nrhebok can add notes to its prompts.\n"), await card(page, "claude-code"));
    assert((await text(page, "[data-missing=claude-desktop]")).includes("rhebok would let it search your notes and give it your lessons when a session starts."), await text(page, "[data-missing=claude-desktop]"));
    await assertPlain(page, "agents without the settings", { widths: [320, 1400] });
    isLost = false;
    await clickButton(page, "Look again");
    await waitForText(page, "rhebok adds notes to its prompts.");
    assert(!(await page.$eval(".integrations", (el) => el.innerText)).includes("rhebok could not read your settings"), "the message is gone");
  },

  "connecting shows what was written, and the keyboard goes to it": async ({ page }) => {
    let list = EVERY;
    let release;
    let sent;
    await openWith(page, EVERY, {
      "/api/agents": async () => json({ agents: list, snippets: SNIPPETS }),
      "/api/agents/connect": async (_, request) => {
        sent = JSON.parse(request.postData());
        await new Promise((resolve) => (release = resolve));
        list = [claude, now(codex, "connected", { instructions: true }), gemini, hermes];
        return json({ agent: list[1], change: { files: ["/home/.codex/config.toml", "/home/.codex/AGENTS.md"], backups: ["/home/.codex/config.toml.rhebok-bak"], notes: ["Codex asks you to trust the hook once (`/hooks`)"] } });
      },
    });
    await page.click("[data-agent=codex] input[type=checkbox]");
    await press(page, button("codex", "Connect"));
    await waitForText(page, "rhebok writes the config of OpenAI Codex CLI.");
    assert((await focused(page)) === "Connect OpenAI Codex CLI", `the keyboard stays on the button: ${await focused(page)}`);
    assert(sent.instructions === true, `the choice for AGENTS.md goes along: ${JSON.stringify(sent)}`);
    await assertPlain(page, "an agent that is being connected", { widths: [390, 1400] });
    release();
    await page.waitForSelector("[data-testid=agent-change]");
    const report = await text(page, "[data-testid=agent-change]");
    assert(report === "rhebok connected OpenAI Codex CLI\nCodex asks you to trust the hook once (/hooks)\nFiles written\n/home/.codex/config.toml\n/home/.codex/AGENTS.md\nCopies of the files as they were\n/home/.codex/config.toml.rhebok-bak\nClose this message", report);
    assert((await focused(page)).startsWith("rhebok connected OpenAI Codex CLI"), `the keyboard is on the report: ${await focused(page)}`);
    assert(await page.$eval("[data-testid=agent-change]", (el) => el.closest("[role=status]") !== null), "a screen reader hears the report");
    assert((await card(page, "codex")).includes("Its AGENTS.md has a text from rhebok on when to search."), await card(page, "codex"));
    await assertPlain(page, "the report after connecting");
    await press(page, "[data-testid=agent-change] .notice-close");
    await page.waitForFunction(() => document.querySelector("[data-testid=agent-change]") === null);
    assert((await focused(page)) === "OpenAI Codex CLI", `after the message is closed the keyboard is at the agent: ${await focused(page)}`);
  },

  "disconnecting asks first, and an answer without changes says so": async ({ page }) => {
    let list = [claude];
    await openWith(page, list, {
      "/api/agents": async () => json({ agents: list, snippets: SNIPPETS }),
      "/api/agents/disconnect": async () => {
        list = [now(claude, "not_connected", { detected: cursor.detected })];
        return json({ agent: list[0], change: { files: [], backups: [], notes: [] } });
      },
    });
    await press(page, button("claude-code", "Disconnect"));
    await waitForText(page, "Remove rhebok from Claude Code?");
    assert((await focused(page)) === "Keep it", `the keyboard is on the safe answer: ${await focused(page)}`);
    await assertPlain(page, "the question before disconnecting");
    await page.keyboard.press("Enter");
    assert((await focused(page)) === "Disconnect Claude Code", `and back where it was: ${await focused(page)}`);
    await page.keyboard.press("Enter");
    await clickButton(page, "Disconnect it");
    await waitForText(page, "Claude Code had nothing from rhebok, so nothing changed");
    assert((await focused(page)).startsWith("Claude Code had nothing"), `the keyboard is on the report: ${await focused(page)}`);
  },

  "connecting an agent that was connected already says so": async ({ page }) => {
    await openWith(page, [codex], { "/api/agents/connect": async () => json({ agent: codex, change: { files: [], backups: [], notes: [] } }) });
    await clickButton(page, "Connect", "data-agent='codex'");
    await waitForText(page, "OpenAI Codex CLI was connected already, so nothing changed");
  },

  "a repair that is refused says why, and the keyboard stays": async ({ page }) => {
    let answer = json({ error: UNREADABLE, unparseable: true }, 422);
    await openWith(page, [gemini], { "/api/agents/connect": async () => answer });
    await press(page, button("gemini", "Repair"));
    await page.waitForSelector("[role=alert] [data-testid=agent-error]");
    const refused = await text(page, "[data-testid=agent-error]");
    assert(refused.startsWith("rhebok could not repair Gemini CLI\n") && refused.endsWith("Nothing was written: the file is exactly as it was. Correct it by hand, then try again.\nClose this message"), refused);
    assert((await focused(page)) === "Repair Gemini CLI", `the keyboard is still on the button: ${await focused(page)}`);
    await assertPlain(page, "a repair that was refused");
    answer = json({ error: "Quit Gemini CLI first" }, 409);
    await page.keyboard.press("Enter");
    await waitForText(page, "Quit Gemini CLI first");
    assert(!(await text(page, "[data-testid=agent-error]")).includes("Nothing was written"), "that is only said when it is known");
  },

  "looking again finds a new agent, and a failure keeps what was known": async ({ page }) => {
    let answer = agents([claude, cursor]);
    await openWith(page, [], { "/api/agents": () => answer() });
    answer = agents([claude, { ...cursor, detected: codex.detected }]);
    await clickButton(page, "Look again");
    await page.waitForSelector("[data-agent=cursor]");
    await page.waitForFunction(() => /rhebok looked again at \d\d:\d\d\./.test(document.querySelector(".page-head [role=status]").innerText));
    answer = async () => json({ error: "the config folder is locked" }, 500);
    await clickButton(page, "Look again");
    await waitForText(page, "rhebok could not look again");
    assert((await page.$("[data-agent=cursor]")) !== null, "the agents are still there");
    await assertPlain(page, "agents that can be out of date");
  },

  "agents that cannot be read say why, and can be asked for again": async ({ page }) => {
    let answer = async () => json({ error: "the config folder is locked" }, 500);
    await answerInstead(page, { "/api/agents": () => answer() });
    await reloadPage(page);
    await openTab(page, "Integrations");
    await waitForText(page, "rhebok could not read the list of coding agents");
    await assertPlain(page, "agents that cannot be read");
    answer = agents([claude]);
    await clickButton(page, "Try again");
    await page.waitForSelector("[data-agent=claude-code]");
    assert((await focused(page)) === "Look again", `the keyboard is on the page: ${await focused(page)}`);
  },

  "the setup checks a typed path, and says what is wrong with it": async ({ page, sandbox }) => {
    await openSetup(page);
    await waitForText(page, "No folder is picked yet");
    const add = () => page.$$eval("main button", (all) => all.find((el) => el.innerText === "Add folder").disabled);
    await typeFolder(page, "notes");
    await waitForText(page, "Use an absolute path, or one that starts with ~/.");
    assert(await add(), "a wrong path cannot be added");
    await assertPlain(page, "a path that is wrong");
    await page.$eval("input[aria-label='folder to index']", (el) => el.select());
    await typeFolder(page, "/no/such/folder");
    await waitForText(page, "/no/such/folder does not exist");
    await page.$eval("input[aria-label='folder to index']", (el) => el.select());
    await typeFolder(page, sandbox.corpus);
    await clickButton(page, "Add folder");
    await typeFolder(page, sandbox.corpus);
    await waitForText(page, "This folder is in the list already.");
    assert(await add(), "a folder is not added twice");
    await page.$eval("input[aria-label='folder to index']", (el) => el.select());
    await typeFolder(page, sandbox.home);
    await page.waitForFunction(() => ![...document.querySelectorAll("main button")].find((el) => el.innerText === "Add folder").disabled);
    await page.keyboard.press("Enter");
    await page.waitForSelector(`[data-item="${sandbox.home}"]`);
    await press(page, `[data-item="${sandbox.corpus}"] button`);
    assert((await focused(page)).replace(/\s+/g, " ") === `Remove ${sandbox.home}`, `the keyboard goes to the next folder: ${await focused(page)}`);
    await page.keyboard.press("Enter");
    await waitForText(page, "No folder is picked yet");
    assert((await focused(page)) === "folder to index", `and then to the field: ${await focused(page)}`);
  },

  "a list of folders that is not saved says why, and stays": async ({ page, sandbox }) => {
    let answer = json({ error: "changed on disk", etag: "other" }, 409);
    await openSetup(page, { "/api/config": async (real, request) => (request.method() === "GET" ? json(await real()) : answer) });
    await typeFolder(page, sandbox.corpus);
    await clickButton(page, "Add folder");
    await clickButton(page, "Save and continue");
    await waitForText(page, "The file config.toml was changed while this page was open.");
    assert((await page.$(`[data-item="${sandbox.corpus}"]`)) !== null, "the list is still there");
    await assertPlain(page, "folders that are not saved");
    answer = json({ error: "the disk is full" }, 500);
    await clickButton(page, "Save and continue");
    await waitForText(page, "the disk is full");
    assert((await focused(page)) === "Save and continue", `the keyboard stays on the button: ${await focused(page)}`);
  },

  "settings that cannot be read in the setup can be asked for again": async ({ page }) => {
    let isBroken = false;
    await openSetup(page, { "/api/config": async (real) => (isBroken ? json({ error: "no config" }, 500) : ((isBroken = true), json(await real()))) });
    await waitForText(page, "rhebok could not read your settings");
    await assertPlain(page, "a setup without settings");
    isBroken = false;
    await clickButton(page, "Try again");
    await waitForText(page, "Folder to index");
    assert((await focused(page)).endsWith("Pick folders"), `the keyboard is on the title of the step: ${await focused(page)}`);
  },

  "the second step shows the same agents, recommends one, and can be passed": async ({ page }) => {
    await openSetup(page, { "/api/index": async (_, request) => (request.method() === "POST" ? json({ error: "an index is already running" }, 409) : json({ run: null })) });
    await goToAgents(page);
    await page.waitForSelector("[data-agent=codex]");
    assert((await card(page, "claude-code")).startsWith("Claude Code\n1.2.3\nRecommended\n") && (await card(page, "claude-code")).includes("rhebok can index its sessions."), await card(page, "claude-code"));
    assert((await page.$$eval("main .tab:not([hidden]) .base-button-main", (all) => all.map((el) => el.innerText))).join() === "Continue", "one main button");
    await assertPlain(page, "the agents in the setup");
    await clickButton(page, "Continue");
    await waitForText(page, "An index is already running. Wait until that one is finished, then try again.");
    await assertPlain(page, "an index that did not start");
  },

  "a setup without agents, or that cannot find out, goes on": async ({ page }) => {
    let answer = async () => json({ error: "the config folder is locked" }, 500);
    await openSetup(page, { "/api/agents": () => answer() });
    await goToAgents(page);
    await waitForText(page, "rhebok could not read the list of coding agents");
    await assertPlain(page, "a setup that cannot read the agents");
    answer = agents([cursor]);
    await clickButton(page, "Try again");
    await waitForText(page, "No coding agent was found on this computer");
    assert((await focused(page)).endsWith("Connect agents"), `the keyboard is on the title of the step: ${await focused(page)}`);
    await assertPlain(page, "a setup without agents");
  },

  "while it indexes the setup says how far it is, and a failure can be tried again": async ({ page }) => {
    let progress = { idle: true };
    let run = null;
    await openSetup(page, {
      "/api/index": async (_, request) => (request.method() === "POST" ? json({ pid: 7, reindex: false }, 202) : json({ run })),
      "/api/progress": async () => (progress ? json(progress) : json(null, 500)),
    });
    await goToAgents(page);
    await clickButton(page, "Continue");
    await waitForText(page, "rhebok gets ready…");
    progress = { pid: 7, phase: "index", pct: 34.7, docs_done: 1204, docs_total: 3466 };
    await waitForText(page, "35%, 1,204 of 3,466 files");
    const bar = await page.$eval("[data-testid=index-progress] [role=progressbar]", (el) => el.ariaValueNow);
    assert(bar === "35", `the bar says ${bar}`);
    await assertPlain(page, "the index in the setup");
    progress = null;
    await waitForText(page, "rhebok does not answer");
    await waitForText(page, "The index run can still be going on.");
    assert(await page.$("[data-testid=index-progress]"), "how far it was stays there");
    progress = { pid: 7, phase: "ocr_recognize", pct: 10, docs_done: 1, docs_total: 10 };
    await waitForText(page, "rhebok reads the words in scanned PDFs.");
    await waitForText(page, "1 of 10 scanned PDFs read");
    run = { pid: 7, reindex: false, finished: true, ok: false, code: 1, log: "/home/index.log" };
    await waitForText(page, "What it wrote is in /home/index.log");
    await assertPlain(page, "an index that failed");
    run = null;
    progress = { idle: true };
    await clickButton(page, "Try again");
    await waitForText(page, "rhebok gets ready…");
    assert((await focused(page)).endsWith("Index"), `the keyboard is on the title of the step: ${await focused(page)}`);
    await clickButton(page, "Skip setup");
    await page.waitForFunction(() => !document.querySelector("[data-testid=onboarding]"));
  },
};
