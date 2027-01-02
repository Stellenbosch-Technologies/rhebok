import { assert, clickButton, openTab, waitForText } from "../helpers.mjs";
import { SNIPPETS, UNREADABLE, agents, button, card, claude, codex, cursor, gemini, goToAgents, hermes, json, now, openSetup, openWith, press, text, typeFolder } from "../coding-agents.mjs";
import { answerInstead, changed, focused } from "../harbour.mjs";
import { assertPlain } from "../measure.mjs";

export const fresh = true;
export const allowErrors = [/status of 409/, /status of 422/, /status of 500/, /ERR_FAILED/, /status of 503/];

const NOTHING = { files: [], backups: [], notes: [] };
const LONG = `/home/${"a-long-folder-name-".repeat(12)}/config.toml`;
const PATH_IN_ARABIC = "/home/ملاحظات/12/يوميات/config.toml";

const noAnswer = async () => json({ error: "locked" }, 500);
const withSetting = (setting) => changed((config) => ({ ...config, effective: { ...config.effective, ...setting } }));

function held(answer) {
  let release;
  const isReleased = new Promise((resolve) => (release = resolve));
  return { answer: async (...given) => (await isReleased, answer(...given)), release };
}

const said = (page) => text(page, ".page-head [role=status]");
const inTheWindow = (page, selector) => page.$eval(selector, (el) => {
  const { top, bottom } = el.getBoundingClientRect();
  return top >= 0 && bottom <= window.innerHeight;
});

const standsOut = (page) => page.evaluate(() => {
  const shown = document.querySelector("main .tab:not([hidden]) .page");
  const edge = shown.getBoundingClientRect().right + 1;
  const texts = document.createTreeWalker(shown, NodeFilter.SHOW_TEXT);
  const out = [...shown.querySelectorAll("input, button")].filter((el) => el.checkVisibility() && el.getBoundingClientRect().right > edge).map((el) => el.outerHTML.slice(0, 60));
  while (texts.nextNode()) {
    const el = texts.currentNode.parentElement;
    if (!el.checkVisibility() || el.closest("pre, .unseen, .setup-steps > li:not([aria-current]) > span:last-child")) continue;
    const place = document.createRange();
    place.selectNodeContents(texts.currentNode);
    if (place.getBoundingClientRect().right > edge) out.push(texts.currentNode.textContent);
  }
  return out;
});

async function assertFitsWithLargeText(page, where) {
  await page.setViewport({ width: 320, height: 700 });
  await page.evaluate(() => { document.documentElement.style.fontSize = "32px"; });
  const out = await standsOut(page);
  await page.evaluate(() => { document.documentElement.style.fontSize = ""; });
  await page.setViewport({ width: 1400, height: 900 });
  assert(out.length === 0, `${where}, these stand out of the page: ${JSON.stringify(out)}`);
}

const indexThat = (answers) => ({
  "/api/index": async (_, request) => (request.method() === "POST" ? json({ pid: 7, reindex: false }, 202) : json({ run: answers.run })),
  "/api/progress": async () => json({ pid: 7, phase: "index", pct: 50, docs_done: 1, docs_total: 2 }),
});

export const tests = {
  "an older answer that comes later does not undo a newer one": async ({ page }) => {
    let answer = agents([codex]);
    await openWith(page, [], { "/api/agents": (...given) => answer(...given), "/api/agents/connect": async () => json({ agent: codex, change: { ...NOTHING, files: ["/home/.codex/config.toml"] } }) });
    const late = held(agents([codex]));
    answer = late.answer;
    await clickButton(page, "Look again");
    await waitForText(page, "Looking for coding agents…");
    answer = agents([now(codex, "connected")]);
    await clickButton(page, "Connect", "data-agent='codex'");
    await page.waitForSelector("[data-agent=codex] [data-state=connected]");
    late.release();
    await page.waitForFunction(() => document.querySelector(".page-head [role=status]").innerText.startsWith("rhebok looked again at"));
    assert((await page.$("[data-agent=codex] [data-state=connected]")) !== null, await card(page, "codex"));
  },

  "two quick presses connect once, and the report waits until you come back": async ({ page }) => {
    let asked = 0;
    const slow = held(async () => json({ agent: codex, change: { ...NOTHING, files: ["/home/.codex/config.toml"] } }));
    await openWith(page, [codex], { "/api/agents/connect": (...given) => ((asked += 1), slow.answer(...given)) });
    await page.$eval(button("codex", "Connect"), (el) => { el.click(); el.click(); });
    await openTab(page, "Memories");
    await page.waitForFunction(() => document.querySelector("h1")?.checkVisibility() === false || [...document.querySelectorAll("h1")].some((el) => el.checkVisibility() && el.innerText === "Memories"));
    slow.release();
    await openTab(page, "Integrations");
    await page.waitForSelector("[data-testid=agent-change]", { visible: true });
    assert(asked === 1, `rhebok was asked ${asked} times`);
  },

  "an agent that still does not work after connecting is not called connected": async ({ page }) => {
    const broken = { ...codex, status: { state: "broken", reason: "the entry points at /home/rhebok, which does not exist; run `rhebok install`" } };
    let list = [codex];
    await openWith(page, list, {
      "/api/agents": async () => json({ agents: list, snippets: SNIPPETS }),
      "/api/agents/connect": async () => ((list = [broken]), json({ agent: broken, change: { ...NOTHING, files: ["/home/.codex/config.toml"] } })),
    });
    await press(page, button("codex", "Connect"));
    await page.waitForSelector("[data-testid=agent-change]");
    const report = await text(page, "[data-testid=agent-change]");
    assert(report.startsWith("rhebok wrote its entry, but OpenAI Codex CLI still needs repair\nThe entry points at /home/rhebok, which does not exist; run rhebok install\nFiles written"), report);
    assert((await page.$eval("[data-testid=agent-change]", (el) => el.dataset.kind)) === "review", "it does not look like a success");
    await assertPlain(page, "an agent that does not work after connecting", { widths: [320, 1400] });
  },

  "a connection that failed halfway says why, although the agent is connected": async ({ page }) => {
    let list = [codex];
    await openWith(page, list, {
      "/api/agents": async () => json({ agents: list, snippets: SNIPPETS }),
      "/api/agents/connect": async () => ((list = [now(codex, "connected")]), json({ error: "AGENTS.md: Permission denied" }, 500)),
    });
    await press(page, button("codex", "Connect"));
    await page.waitForSelector("[data-testid=agent-error]");
    assert((await card(page, "codex")).includes("AGENTS.md: Permission denied"), await card(page, "codex"));
  },

  "a refusal that is out of date does not come back": async ({ page }) => {
    let list = [codex];
    await openWith(page, list, {
      "/api/agents": async () => json({ agents: list, snippets: SNIPPETS }),
      "/api/agents/connect": async () => json({ error: "Quit Codex first" }, 409),
    });
    const lookAgainAt = async (state) => {
      list = [now(codex, state)];
      await clickButton(page, "Look again");
      await page.waitForFunction((s) => document.querySelector("[data-agent=codex] [data-testid=agent-status]").dataset.state === s, { timeout: 5_000 }, state);
      return page.$("[data-testid=agent-error]");
    };
    await press(page, button("codex", "Connect"));
    await waitForText(page, "Quit Codex first");
    assert((await lookAgainAt("not_connected")) !== null, "nothing changed, so the refusal stays");
    assert((await lookAgainAt("connected")) === null, "connected in another place");
    assert((await lookAgainAt("not_connected")) === null, "and disconnected again");
  },

  "a connection is reported also when the agents cannot be read again": async ({ page }) => {
    let isLocked = false;
    await openWith(page, [codex], {
      "/api/agents": async () => (isLocked ? json({ error: "the config folder is locked" }, 500) : json({ agents: [codex], snippets: SNIPPETS })),
      "/api/agents/connect": async () => ((isLocked = true), json({ agent: now(codex, "connected"), change: { ...NOTHING, files: ["/home/.codex/config.toml"] } })),
    });
    await press(page, button("codex", "Connect"));
    await page.waitForSelector("[data-testid=agent-change]");
    const state = await page.$eval("[data-agent=codex] [data-testid=agent-status]", (el) => el.dataset.state);
    assert(state === "connected" && (await card(page, "codex")).includes("/home/.codex/config.toml"), `${state}: ${await card(page, "codex")}`);
    await waitForText(page, "rhebok could not look again");
  },

  "two agents that are connected at the same time are both reported": async ({ page }) => {
    const readings = [];
    let isOpening = true;
    await openWith(page, [codex, gemini], {
      "/api/agents": (...given) => {
        if (isOpening) return agents([codex, gemini])(...given);
        return new Promise((resolve) => readings.push((answer) => resolve(answer())));
      },
      "/api/agents/connect": async (_, request) => {
        const { agent } = JSON.parse(request.postData());
        return json({ agent: now(agent === "codex" ? codex : gemini, "connected"), change: { ...NOTHING, files: [`/home/${agent}`] } });
      },
    });
    isOpening = false;
    const isAsked = async (times) => {
      for (let i = 0; readings.length < times && i < 100; i += 1) await new Promise((resolve) => setTimeout(resolve, 50));
      assert(readings.length === times, `the agents are read ${readings.length} times`);
    };
    await press(page, button("codex", "Connect"));
    await isAsked(1);
    await press(page, button("gemini", "Repair"));
    await isAsked(2);
    readings[0](agents([now(codex, "connected"), gemini]));
    await page.waitForSelector("[data-agent=codex] [data-state=connected]");
    readings[1](async () => json({ error: "the config folder is locked" }, 500));
    for (const id of ["codex", "gemini"]) {
      await page.waitForSelector(`[data-agent=${id}] [data-testid=agent-change]`);
      assert((await page.$(`[data-agent=${id}] [data-state=connected]`)) !== null, `${id}: ${await card(page, id)}`);
    }
  },

  "a repair writes an old text in AGENTS.md anew, without asking": async ({ page }) => {
    const outdated = { ...codex, instructions: true, status: { state: "stale", reason: "the AGENTS.md guidance block is out of date" } };
    let sent;
    await openWith(page, [outdated], { "/api/agents/connect": async (_, request) => ((sent = JSON.parse(request.postData())), json({ agent: outdated, change: NOTHING })) });
    assert((await page.$("[data-agent=codex] input[type=checkbox]")) === null, "a text that is there already is not a choice");
    await clickButton(page, "Repair", "data-agent='codex'");
    await page.waitForSelector("[data-testid=agent-change]");
    assert(sent.instructions === true, `the text goes along: ${JSON.stringify(sent)}`);
    const report = await text(page, "[data-testid=agent-change]");
    assert(report.startsWith("Nothing changed, and OpenAI Codex CLI still needs repair"), report);
  },

  "the part of an agent stays in place while it is disconnected, also when it is not found any more": async ({ page }) => {
    let list = [claude, now(cursor, "connected")];
    await openWith(page, list, {
      "/api/agents": async () => json({ agents: list, snippets: SNIPPETS }),
      "/api/agents/disconnect": async () => ((list = [claude, cursor]), json({ agent: cursor, change: { files: ["/home/.hermes/plugins/rhebok"], backups: [], notes: [] } })),
    });
    await page.$eval("[data-agent=cursor]", (el) => { window.part = el; });
    await press(page, button("cursor", "Disconnect"));
    await clickButton(page, "Disconnect it");
    await page.waitForSelector("[data-testid=agent-change]");
    assert(await page.evaluate(() => window.part === document.querySelector("[data-agent=cursor]")), "a screen reader hears only a place that was there before");
    const report = await text(page, "[data-testid=agent-change]");
    assert(report === "rhebok disconnected Cursor\nFiles changed or removed\n/home/.hermes/plugins/rhebok\nClose this message", report);
    assert((await focused(page)).startsWith("rhebok disconnected Cursor"), await focused(page));
    await press(page, "[data-testid=agent-change] .notice-close");
    await page.waitForFunction(() => document.querySelector("[data-testid=agent-change]") === null);
    assert((await focused(page)) === "Integrations", `the agent goes to the others, and the keyboard is at the title: ${await focused(page)}`);
  },

  "the report comes into the window, and the keyboard shows where it is": async ({ page }) => {
    let answer = json({ agent: codex, change: { ...NOTHING, files: ["/home/.codex/config.toml"] } });
    await openWith(page, [codex, gemini], { "/api/agents/connect": async () => answer });
    await page.setViewport({ width: 390, height: 500 });
    const pressAtTheEdge = async (selector) => {
      await page.$eval(selector, (el) => el.scrollIntoView({ block: "end" }));
      await page.$eval(selector, (el) => el.focus({ preventScroll: true }));
      await page.keyboard.press("Enter");
    };
    await pressAtTheEdge(button("codex", "Connect"));
    await page.waitForSelector("[data-testid=agent-change]");
    assert(await inTheWindow(page, "[data-testid=agent-change]"), "the report is in the window");
    const ring = await page.$eval("[data-testid=agent-change]", (el) => getComputedStyle(el).outlineStyle);
    assert(ring === "solid", `the report shows that it has the focus: ${ring}`);
    answer = json({ error: "Quit Gemini CLI first" }, 409);
    await pressAtTheEdge(button("gemini", "Repair"));
    await page.waitForSelector("[data-testid=agent-error]");
    assert(await inTheWindow(page, "[data-testid=agent-error]"), "the refusal is in the window");
    assert(await inTheWindow(page, button("gemini", "Repair")), "and so is the button that has the focus");
  },

  "a refused repair is called a repair, and a server that is gone is said in words": async ({ page }) => {
    await openWith(page, [gemini, codex], { "/api/agents/connect": async () => json({ error: UNREADABLE, unparseable: true }, 422) });
    await clickButton(page, "Repair", "data-agent='gemini'");
    await waitForText(page, "rhebok could not repair Gemini CLI");
    await page.evaluate(() => { window.fetch = () => Promise.reject(new TypeError("Failed to fetch")); });
    await clickButton(page, "Connect", "data-agent='codex'");
    await waitForText(page, "rhebok could not connect OpenAI Codex CLI");
    assert(!(await card(page, "codex")).includes("Failed to fetch"), await card(page, "codex"));
    await waitForText(page, "rhebok could not look again");
  },

  "a second try that fails says so, and the keyboard stays": async ({ page }) => {
    await answerInstead(page, { "/api/agents": noAnswer });
    await openWith(page, [claude]);
    await answerInstead(page, { "/api/agents": noAnswer });
    await press(page, ".page-head button");
    await page.waitForFunction(() => /rhebok tried again at \d\d:\d\d, and it failed\./.test(document.querySelector(".page-head [role=status]").innerText));
    assert(!(await said(page)).includes("looked again"), await said(page));
    assert((await focused(page)) === "Look again", `the keyboard stays on the button: ${await focused(page)}`);
  },

  "in the setup a second try that fails says so, and the keyboard stays": async ({ page }) => {
    let isBroken = false;
    await openSetup(page, { "/api/agents": noAnswer, "/api/config": async (real) => (isBroken ? json({ error: "no config" }, 500) : ((isBroken = true), json(await real()))) });
    const fails = async (what) => {
      await waitForText(page, `rhebok could not read ${what}`);
      await page.evaluate(() => [...document.querySelectorAll("main button")].find((el) => el.innerText === "Try again").focus());
      await page.keyboard.press("Enter");
      await page.waitForFunction(() => [...document.querySelectorAll("main [role=status]")].some((el) => /rhebok tried again at \d\d:\d\d, and it failed\./.test(el.innerText)));
      assert((await focused(page)) === "Try again", `the keyboard stays on the button: ${await focused(page)}`);
    };
    await fails("your settings");
    isBroken = false;
    await clickButton(page, "Try again");
    await waitForText(page, "Folder to index");
    await goToAgents(page);
    await fails("the list of coding agents");
  },

  "what connecting writes is also said when the first agent to connect comes later": async ({ page }) => {
    let list = [claude];
    await openWith(page, list, { "/api/agents": async () => json({ agents: list, snippets: SNIPPETS }) });
    assert(!(await text(page, "main")).includes(".rhebok-bak"), "there is nothing to connect yet");
    list = [claude, codex, hermes];
    await clickButton(page, "Look again");
    await page.waitForSelector("[data-agent=codex]");
    assert((await card(page, "codex")).includes(".rhebok-bak"), await card(page, "codex"));
    assert(!(await card(page, "hermes")).includes(".rhebok-bak"), "it is said once");
  },

  "an agent that would get no notes does not promise them": async ({ page }) => {
    const off = { "/api/config": withSetting({ prehook: { injector: "off" }, sources: [] }) };
    const elsewhere = { ...hermes, status: { state: "not_connected" }, detected: cursor.detected };
    await openWith(page, [now(claude, "not_connected"), codex, elsewhere], off);
    await waitForText(page, "rhebok adds no notes to its prompts, as “Who adds context” is set.");
    assert(!(await card(page, "claude-code")).includes("rhebok adds notes to its prompts."), await card(page, "claude-code"));
    assert((await card(page, "codex")).includes("rhebok adds notes to its prompts."), "the setting does not count for Codex");
    assert(!(await text(page, "[data-missing=hermes]")).includes("add notes"), await text(page, "[data-missing=hermes]"));
    await openSetup(page, { "/api/agents": agents([claude]), ...off });
    await goToAgents(page);
    await waitForText(page, "rhebok adds no notes to its prompts, as “Who adds context” is set.");
  },

  "the question goes away when the agent is not connected any more": async ({ page }) => {
    let list = [claude];
    await openWith(page, list, { "/api/agents": async () => json({ agents: list, snippets: SNIPPETS }) });
    await clickButton(page, "Disconnect", "data-agent='claude-code'");
    await waitForText(page, "Remove rhebok from Claude Code?");
    list = [now(claude, "not_connected")];
    await clickButton(page, "Look again");
    await page.waitForSelector("[data-agent=claude-code] [data-state=not_connected]");
    assert((await page.$("[role=alertdialog]")) === null, "there is nothing to remove");
  },

  "long and Arabic names and paths can be read, also with text twice as large": async ({ page }) => {
    const long = { ...claude, name: "وكيل البرمجة", detected: { installed: true, version: `1.2.3-${"build".repeat(20)}`, config_path: LONG } };
    const arabic = { ...gemini, detected: { ...gemini.detected, config_path: PATH_IN_ARABIC }, status: { state: "broken", reason: `${LONG} cannot be read` } };
    await openWith(page, [long, arabic, codex, cursor], { "/api/agents/connect": async () => json({ agent: codex, change: { files: [LONG], backups: [LONG], notes: [`removed ${LONG}`] } }) });
    await clickButton(page, "Connect", "data-agent='codex'");
    await page.waitForSelector("[data-testid=agent-change]");
    await assertPlain(page, "long names and paths");
    await assertFitsWithLargeText(page, "Integrations");
    const order = await page.$eval("[data-agent=gemini] .agent-facts dd", (el) => {
      const texts = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      const lefts = [];
      while (texts.nextNode()) {
        const place = document.createRange();
        place.selectNodeContents(texts.currentNode);
        lefts.push([texts.currentNode.textContent, place.getBoundingClientRect().left]);
      }
      return { text: el.textContent, inOrder: lefts.length > 1 && lefts.every(([, left], i) => i === 0 || left >= lefts[i - 1][1]) };
    });
    assert(order.text === PATH_IN_ARABIC && order.inOrder, `the folders stand in the order of the path: ${JSON.stringify(order)}`);
  },

  "every step of the setup fits with text twice as large, and with many folders": async ({ page }) => {
    const folders = Array.from({ length: 200 }, (_, i) => `/home/ملاحظات/${"folder-".repeat(i % 20)}${i}`);
    let isOpen = false;
    await openSetup(page, { "/api/config": async (real) => { const config = await real(); if (isOpen) config.effective.sources = folders; isOpen = true; return json(config); }, ...indexThat({ run: null }) });
    await page.waitForSelector("[data-item]");
    assert((await page.$$("[data-item]")).length === 200, "every folder is there");
    await typeFolder(page, "notes");
    await waitForText(page, "Use an absolute path");
    await assertFitsWithLargeText(page, "the first step");
    await goToAgents(page);
    await page.waitForSelector("[data-agent]");
    await assertFitsWithLargeText(page, "the second step");
    await clickButton(page, "Continue");
    await waitForText(page, "50%, 1 of 2 files");
    await assertFitsWithLargeText(page, "the third step");
  },

  "Enter adds a folder also when its path is not checked yet, and says so": async ({ page, sandbox }) => {
    await openSetup(page);
    await typeFolder(page, sandbox.corpus);
    await page.keyboard.press("Enter");
    await page.waitForSelector(`[data-item="${sandbox.corpus}"]`);
    const answer = () => text(page, "#setup-folder-answer");
    assert((await answer()) === `${sandbox.corpus} is in the list now.`, await answer());
    await typeFolder(page, "/no/such/folder");
    await page.keyboard.press("Enter");
    await waitForText(page, "/no/such/folder does not exist");
    assert((await page.$$("[data-item]")).length === 1, "a wrong path is not added");
    assert(!(await answer()).includes("in the list now"), await answer());
  },

  "folders that somebody else added on disk are not lost": async ({ page, sandbox }) => {
    let onDisk = [];
    let sent;
    await openSetup(page, {
      "/api/config": async (real, request) => {
        if (request.method() === "POST") {
          sent = JSON.parse(request.postData());
          if (onDisk.length === 0) return (onDisk = ["/home/papers"]), json({ error: "changed on disk", etag: "other" }, 409);
          return json({ error: "the disk is full" }, 500);
        }
        const config = await real();
        return json({ ...config, effective: { ...config.effective, sources: onDisk } });
      },
    });
    await typeFolder(page, sandbox.corpus);
    await clickButton(page, "Add folder");
    await clickButton(page, "Save and continue");
    await page.waitForSelector("[data-item='/home/papers']");
    await clickButton(page, "Save and continue");
    await waitForText(page, "the disk is full");
    assert(sent.set.sources.join() === [sandbox.corpus, "/home/papers"].join(), `both folders are saved: ${JSON.stringify(sent.set)}`);
  },

  "the setup never says that nothing is indexed when that is not true": async ({ page }) => {
    const index = { run: null };
    await openSetup(page, { ...indexThat(index), "/api/graph": held(async (real) => json(await real())).answer });
    await waitForText(page, "Nothing is indexed yet.");
    await goToAgents(page);
    await clickButton(page, "Continue");
    await waitForText(page, "50%, 1 of 2 files");
    const setup = () => text(page, "[data-testid=onboarding]");
    assert(!(await setup()).includes("Nothing is indexed yet"), await setup());
    index.run = { pid: 7, reindex: false, finished: true, ok: false, code: 1, log: "/home/index.log" };
    await waitForText(page, "The index is not up to date");
    assert(!(await setup()).includes("are not indexed"), await setup());
    index.run = null;
    await clickButton(page, "Try again");
    await waitForText(page, "50%, 1 of 2 files");
    index.run = { pid: 7, reindex: false, finished: true, ok: true, code: 0, log: "" };
    await waitForText(page, "The index is ready.");
    assert(!(await setup()).includes("Nothing is indexed yet"), await setup());
    await assertPlain(page, "a setup that is ready");
  },

  "a setup that you skipped does not bring you to Search later": async ({ page }) => {
    const slow = held(async (real) => json(await real()));
    await openSetup(page, { ...indexThat({ run: { pid: 7, reindex: false, finished: true, ok: true, code: 0, log: "" } }), "/api/graph": slow.answer });
    await goToAgents(page);
    await clickButton(page, "Continue");
    await waitForText(page, "The index is ready.");
    await openTab(page, "Memories");
    await waitForText(page, "What rhebok remembers");
    slow.release();
    await page.evaluate(() => fetch("/api/graph").then((r) => r.json()).then(() => new Promise((resolve) => setTimeout(resolve, 100))));
    assert((await page.$eval("nav [aria-current]", (el) => el.innerText.trim())) === "Memories", "you stay where you went");
  },

  "the setup waits with the next step while it connects an agent": async ({ page }) => {
    const slow = held(async () => json({ agent: codex, change: { ...NOTHING, files: ["/home/.codex/config.toml"] } }));
    await openSetup(page, { "/api/agents": agents([codex]), "/api/agents/connect": slow.answer });
    await goToAgents(page);
    const waits = () => page.$$eval("main button", (all) => all.find((el) => el.innerText === "Continue").disabled);
    assert(!(await waits()), "you can go on without an agent");
    await clickButton(page, "Connect", "data-agent='codex'");
    await waitForText(page, "Connecting…");
    assert(await waits(), "the next step waits");
    slow.release();
    await page.waitForSelector("[data-testid=agent-change]");
    assert(!(await waits()), "and then you can go on");
  },

  "an older check of a path does not count for the path that you type now": async ({ page }) => {
    const old = held(async () => json({ errors: [{ path: "sources", message: "/home/a does not exist" }] }));
    const isOld = (request) => JSON.parse(request.postData()).set.sources.includes("/home/a");
    let asked;
    const wasAsked = new Promise((resolve) => (asked = resolve));
    await openSetup(page, { "/api/config/check": async (real, request) => (isOld(request) ? (asked(), old.answer()) : json({ errors: [] })) });
    await typeFolder(page, "/home/a");
    await wasAsked;
    await typeFolder(page, "bc");
    const canAdd = () => [...document.querySelectorAll("main button")].some((el) => el.innerText === "Add folder" && !el.disabled);
    await page.waitForFunction(canAdd);
    const answered = page.waitForResponse((response) => response.url().endsWith("/api/config/check"));
    old.release();
    await answered;
    await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 100)));
    assert(await page.evaluate(canAdd), "the folder can still be added");
    assert(!(await text(page, "#setup-folder-answer")).includes("does not exist"), await text(page, "#setup-folder-answer"));
  },

  "the first question is about the note with the most passages, and never about a session": async ({ page }) => {
    const node = (id, chunks, source_type = "markdown") => ({ id, title: `The ${id}`, source_type, chunks, inbound: 0 });
    await openSetup(page, {
      ...indexThat({ run: { pid: 7, reindex: false, finished: true, ok: true, code: 0, log: "" } }),
      "/api/graph": changed((graph) => ({ ...graph, nodes: [node("harbour", 2), node("lighthouse", 9), node("session", 40, "transcript")] })),
    });
    await goToAgents(page);
    await clickButton(page, "Continue");
    await page.waitForSelector("input[placeholder^='Search']");
    await page.waitForFunction(() => document.querySelector("input[placeholder^='Search']").value !== "");
    const question = await page.$eval("input[placeholder^='Search']", (el) => el.value);
    assert(question === "what do my notes say about The lighthouse", question);
  },
};
