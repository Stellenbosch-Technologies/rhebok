import { assert, clickButton, openTab, waitForText } from "../helpers.mjs";
import { focused } from "../harbour.mjs";
import { claude } from "../coding-agents.mjs";
import { assertPlain } from "../measure.mjs";
import { ALL_BROKEN, ALL_FINE, ANSWERS, EMBED, FINDS, has, INDEX, INSTALL, install, isOff, json, lacks, LOCAL, LOCKED, MEASURED, NEWER, OLLAMA, openHealth, pressKey, PROCESS, PROJECT, REFUSES, ROOT, run, skip, SKIPPED, SKIPPED_FILES, stats, text, TITLE, updating, VERSION, version, waitForTitle, WORDS } from "../health-states.mjs";

export const fresh = true;
export const allowErrors = [/status of 4\d\d/, /status of 5\d\d/];

const LONG = `/Users/anna/${"a-very-long-folder-name-without-end/".repeat(9)}note.md`;
const ARABIC = "/Users/anna/notes/ملاحظات الميناء/سجل المد والجزر.md";
const AWAY = "Memories";
const INSTALL_CARD = "[data-testid=install-card]";

const gate = () => {
  let open;
  const held = new Promise((resolve) => (open = resolve));
  return { held, open };
};

async function waitForWords(page, selector, words) {
  await page.waitForFunction((s, w) => document.querySelector(s)?.innerText.replace(/\s+/g, " ").includes(w), { timeout: 10_000 }, selector, words).catch(async () => {
    throw new Error(`“${words}” does not come:\n${await text(page, selector)}`);
  });
}

async function leaveAndComeBack(page) {
  await openTab(page, AWAY);
  await waitForTitle(page, AWAY);
  await openTab(page, "Health");
}

const loseTheServer = (page) => page.evaluate(() => {
  window.realFetch = window.fetch;
  window.fetch = () => Promise.reject(new TypeError("Failed to fetch"));
});

export const tests = {
  "an old answer of the checks never takes the place of a newer one": async ({ page }) => {
    const slow = gate();
    let asked = 0;
    await openHealth(page, { "/api/install": async () => {
      asked += 1;
      if (asked > 1) return json(install());
      await slow.held;
      return json(install(ALL_BROKEN));
    } }, true);
    await leaveAndComeBack(page);
    await waitForTitle(page, "rhebok works");
    slow.open();
    await page.waitForNetworkIdle({ idleTime: 300, concurrency: 1 }).catch(() => {});
    assert((await text(page, TITLE)) === "rhebok works", `the old answer came last: ${await text(page, TITLE)}`);
  },

  "while the first checks run, Check again is off": async ({ page }) => {
    const slow = gate();
    await openHealth(page, { "/api/install": async () => { await slow.held; return json(install()); } }, true);
    assert(await isOff(page, "Checking…"), "the button says that the checks run");
    slow.open();
    await waitForTitle(page, "rhebok works");
    assert(!(await isOff(page, "Check again")), "and then it can be pressed");
  },

  "Check again also reads what is indexed when that failed": async ({ page }) => {
    let answer = json({ error: "the index was made by a newer rhebok", stable: true }, 500);
    await openHealth(page, { "/api/stats": async () => answer });
    await waitForTitle(page, "1 thing needs your attention");
    assert((await text(page, WORDS)) === "Something is wrong with the index.", await text(page, WORDS));
    answer = json(stats());
    await pressKey(page, "Check again");
    await waitForTitle(page, "rhebok works");
    await page.waitForSelector(INDEX);
  },

  "embeddings that failed are tested again when a person comes back": async ({ page }) => {
    let answer = REFUSES;
    await openHealth(page, { "/api/embed/test": async () => json(answer) });
    await waitForTitle(page, "1 thing needs your attention");
    answer = ANSWERS;
    await leaveAndComeBack(page);
    await waitForTitle(page, "rhebok works");
  },

  "after a connection the button stays off until the checks are read again": async ({ page }) => {
    const slow = gate();
    let isConnected = false;
    let asked = 0;
    await openHealth(page, {
      "/api/install": async () => {
        if (!isConnected) return json(install(ALL_BROKEN));
        await slow.held;
        return json(install());
      },
      "/api/agents/connect": async () => {
        asked += 1;
        isConnected = true;
        return json({ agent: claude, change: { files: ["/a"], backups: [], notes: [] } });
      },
    });
    await pressKey(page, "Connect Claude Code");
    await page.keyboard.press("Enter");
    await waitForText(page, "rhebok connected Claude Code");
    assert(await isOff(page, "Connecting…"), "nobody can connect twice");
    slow.open();
    await waitForTitle(page, "rhebok works");
    assert(asked === 1, `one press, one request: ${asked}`);
  },

  "a connection that still needs repair is not called connected": async ({ page }) => {
    const agent = { ...claude, status: { state: "stale", reason: "the hook is out of date; run `rhebok connect claude-code`" } };
    await openHealth(page, {
      "/api/install": install(ALL_BROKEN),
      "/api/agents/connect": async () => json({ agent, change: { files: ["/Users/anna/.claude/settings.json"], backups: [], notes: [] } }),
    });
    await pressKey(page, "Connect Claude Code");
    await waitForWords(page, "[role=status] [data-testid=agent-change]", "rhebok wrote its entry, but Claude Code still needs repair");
    await has(page, "[data-testid=agent-change]", "The hook is out of date; run rhebok connect claude-code");
    assert((await page.$eval("[data-testid=agent-change]", (el) => el.dataset.kind)) === "review", "it does not look like a success");
    await assertPlain(page, "a connection on Health that still needs repair", { widths: [320, 1400] });
  },

  "a command in an error looks like a command": async ({ page }) => {
    const errors = [{ path: "", message: "expected `=`", line: 3 }];
    await openHealth(page, { "/api/install": install(ALL_FINE, { errors }), "/api/embed/test": { ...REFUSES, error: "Ollama is not running; start it with `ollama serve`" } });
    await waitForWords(page, `${EMBED} [role=status]`, "start it with ollama serve");
    const codes = await page.$$eval(`${INSTALL_CARD} :is([data-config-error], [role=status]) code`, (all) => all.map((el) => el.innerText));
    assert(codes.join() === "config.toml,=,ollama serve", codes.join());
  },

  "a group of skipped files stays as it was when the filter is used and cleared": async ({ page }) => {
    await openHealth(page, { "/api/stats": stats({ skipped: SKIPPED_FILES }) });
    await page.waitForSelector(SKIPPED);
    await clickButton(page, "Show 60 files: Empty sessions");
    await clickButton(page, "Show all 60 files: Empty sessions");
    await page.type(`${SKIPPED} input[type=search]`, "locked");
    await page.waitForFunction(() => !document.querySelector("[data-skip-group=empty]"));
    await page.$eval(`${SKIPPED} input[type=search]`, (el) => el.select());
    await page.keyboard.press("Backspace");
    await page.waitForSelector("[data-skip-group=empty]");
    const files = await page.$$eval("[data-skip-group=empty] .health-file", (all) => all.length);
    assert(files === 60, `all the files are still there: ${files}`);
    await has(page, "[data-skip-group=empty]", "Hide 60 files");
    await lacks(page, "[data-skip-group=unreadable]", "Hide 1 file");
  },

  "the lowest relevance is the number that is set": async ({ page }) => {
    for (const [hook_threshold, words] of [[0.625, "0.625"], [0.8199999928474426, "0.82"]]) {
      await openHealth(page, { "/api/stats": stats({ hook_threshold }) });
      await page.waitForSelector(FINDS);
      await has(page, FINDS, `It adds only notes with a relevance of ${words} or more.`);
    }
  },

  "the words about a build that is not installed stand there only when the program is another one": async ({ page }) => {
    await openHealth(page, { "/api/install": install([...ALL_FINE.slice(0, 4), ALL_BROKEN[4]]) });
    await waitForTitle(page, "1 thing needs your attention");
    await lacks(page, "[data-testid=install-card]", "a build that is not installed");
    await openHealth(page, { "/api/install": install(ALL_BROKEN) });
    await waitForTitle(page, "5 things need your attention");
    await has(page, "[data-testid=install-card]", "a build that is not installed");
  },

  "a dashboard that is gone does not keep the title that rhebok works": async ({ page }) => {
    await openHealth(page);
    await waitForTitle(page, "rhebok works");
    await loseTheServer(page);
    await waitForTitle(page, "The dashboard does not answer");
    await has(page, WORDS, "What stands below can be old.");
    await assertPlain(page, "Health without a dashboard", { widths: [320, 1400] });
    await page.evaluate(() => { window.fetch = window.realFetch; });
    await waitForTitle(page, "rhebok works");
  },

  "when the dashboard answers again, the checks and the numbers are read again": async ({ page }) => {
    let answer = stats({ documents: 1284 });
    await openHealth(page, { "/api/stats": async () => json(answer) });
    await waitForTitle(page, "rhebok works");
    await loseTheServer(page);
    await pressKey(page, "Check again");
    await waitForWords(page, "main .tab:not([hidden])", "This page tries again by itself");
    answer = stats({ documents: 2345 });
    await page.evaluate(() => { window.fetch = window.realFetch; });
    await waitForTitle(page, "rhebok works");
    await waitForWords(page, "main .tab:not([hidden])", "1,847 notes");
    await page.waitForFunction(() => !document.querySelector("main .tab:not([hidden])").innerText.includes("rhebok does not answer"), { timeout: 10_000 });
  },

  "a second try that fails again is read out": async ({ page }) => {
    for (const path of ["/api/install", "/api/stats"]) {
      await openHealth(page, { [path]: async () => json({ error: "the disk is locked", stable: true }, 500) });
      await waitForWords(page, "main .tab:not([hidden]) [role=alert]", "the disk is locked");
      await page.waitForNetworkIdle({ idleTime: 300 }).catch(() => {});
      await page.$eval(WORDS, (el) => {
        window.heard = [];
        new MutationObserver(() => window.heard.push(el.innerText)).observe(el, { childList: true, characterData: true, subtree: true });
      });
      await pressKey(page, "Try again");
      await page.waitForFunction(() => window.heard.length >= 2, { timeout: 10_000 }).catch(() => {});
      const heard = await page.evaluate(() => window.heard);
      assert(heard[0] === "Checking again…" && heard.at(-1) !== "Checking again…", `${path}: ${JSON.stringify(heard)}`);
    }
  },

  "large numbers are written in one way": async ({ page }) => {
    const files = Array.from({ length: 1200 }, (_, i) => skip(`${PROJECT}/session-${i}.jsonl`, "empty", "empty transcript"));
    await openHealth(page, { "/api/stats": stats({ memory: { fact: 1200, lesson: 4567, episode: 41 }, skipped: files }) });
    const all = await text(page, "main .tab:not([hidden])");
    const plain = all.replace("1024 dimensions", "").match(/(?<![\d,.:-])\d{4,}(?![\d:-])/g) ?? [];
    assert(all.includes("1,200") && all.includes("4,567") && plain.length === 0, `numbers without a comma: ${plain.join(", ")}\n${all}`);
  },

  "the installed version stays there during and after an update": async ({ page }) => {
    let now = version({ ...NEWER, update: updating() });
    await openHealth(page, { "/api/version": async () => json(now) });
    await waitForWords(page, VERSION, "Updating to 0.5.0");
    await has(page, VERSION, "You have rhebok 0.4.0.");
    now = version({ update: updating({ phase: "done", message: "", done: true, ok: true }) });
    await waitForWords(page, VERSION, "rhebok is updated to 0.5.0");
    await has(page, VERSION, "This dashboard still runs rhebok 0.4.0.");
  },

  "an update that started is not called a failure when the version cannot be read": async ({ page }) => {
    let isStarted = false;
    let reads = 0;
    await openHealth(page, {
      "/api/version": async () => {
        if (!isStarted) return json(version(NEWER));
        reads += 1;
        return reads === 1 ? json({}, 500) : json(version({ ...NEWER, update: updating() }));
      },
      "/api/update": async () => { isStarted = true; return json({}); },
    });
    await pressKey(page, "Update");
    await waitForWords(page, VERSION, "Updating to 0.5.0");
    await lacks(page, VERSION, "The update did not start");
  },

  "the question before a restart goes away with the index run": async ({ page }) => {
    let progress = run();
    await openHealth(page, { "/api/progress": async () => json(progress) });
    await waitForText(page, "An index run is going on.");
    await pressKey(page, "Restart");
    await waitForText(page, "Stop the index run and restart?");
    await has(page, "[role=alertdialog]", "What it has not saved yet is lost.");
    await lacks(page, VERSION, "An index run is going on.");
    progress = { idle: true };
    await page.waitForFunction(() => !document.querySelector("[role=alertdialog]"), { timeout: 10_000 });
    assert((await focused(page)) === "Restart", `the keyboard is back: ${await focused(page)}`);
  },

  "a dashboard that stays away gets the command that starts one": async ({ page }) => {
    let pid = 1;
    await openHealth(page, { "/api/version": async () => (pid ? json(version({ pid })) : json({}, 500)), "/api/restart": async () => { pid = 0; return json({ started: true, pid: 2, dashboard_pid: 1 }); } });
    await pressKey(page, "Restart");
    await waitForText(page, "This page loads again when the new dashboard answers.");
    await page.evaluate((later) => { const now = Date.now; Date.now = () => now() + later; }, 60_000);
    await waitForText(page, "The dashboard did not come back");
    assert((await text(page, `${VERSION} [role=alert] .command code`)) === "rhebok dashboard", "“rhebok restart” finds nothing to restart then");
  },

  "an index run that has not reported yet says that it goes on": async ({ page }) => {
    const state = { pid: 9, reindex: false, finished: false, ok: null, code: null, log: "/tmp/index.log" };
    let run = null;
    await openHealth(page, { "/api/index": async (_, request) => (request.method() === "POST" ? ((run = state), json({ pid: 9, reindex: false }, 202)) : json({ run })) });
    await pressKey(page, "Index now");
    await waitForWords(page, INDEX, "Preparing…");
  },

  "a run that did not start is not called an old index": async ({ page }) => {
    await openHealth(page, { "/api/index": async () => json({ error: "an index is already running" }, 409) });
    await pressKey(page, "Index now");
    await waitForWords(page, INDEX, "The index run did not start");
    await lacks(page, INDEX, "The index is not up to date");
  },

  "scanned PDFs do not wait for the next run while one goes on": async ({ page }) => {
    await openHealth(page, { "/api/progress": run(), "/api/stats": stats({ ocr_pending: ["/a.pdf"] }) });
    await waitForText(page, "40%, 512 of 1,284 files");
    await lacks(page, "[data-testid=ocr-queue]", "next index run");
  },

  "nothing indexed: the page does not speak of a run that never was": async ({ page }) => {
    await openHealth(page, { "/api/stats": stats({ documents: 0, chunks: 0, by_source: {}, sessions_by_agent: {}, model: null }) });
    await page.waitForSelector(SKIPPED);
    await has(page, INDEX, "Nothing is indexed yet.");
    await lacks(page, INDEX, "0 notes");
    await has(page, SKIPPED, "Nothing is indexed yet, so nothing was skipped.");
    await lacks(page, SKIPPED, "The last index run");
  },

  "one note comes from one place": async ({ page }) => {
    await openHealth(page, { "/api/stats": stats({ documents: 1, chunks: 1, by_source: { markdown: 1 }, sessions_by_agent: {} }) });
    await page.waitForSelector(INDEX);
    await has(page, INDEX, "1 note with 1 passage It comes from 1 Markdown file. The model that reads it is");
  },

  "an old test of the embeddings never takes the place of a newer one": async ({ page }) => {
    const slow = gate();
    let embed = OLLAMA;
    let asked = 0;
    await openHealth(page, { "/api/install": async () => json(install(ALL_FINE, { embed })), "/api/embed/local": PROCESS, "/api/embed/test": async () => {
      asked += 1;
      if (asked > 1) return json(ANSWERS);
      await slow.held;
      return json(REFUSES);
    } }, true);
    await page.waitForSelector(EMBED);
    embed = LOCAL;
    await leaveAndComeBack(page);
    await waitForTitle(page, "rhebok works");
    slow.open();
    await page.waitForNetworkIdle({ idleTime: 300, concurrency: 1 }).catch(() => {});
    assert((await text(page, TITLE)) === "rhebok works", `the old test came last: ${await text(page, TITLE)}`);
  },

  "each test of the embeddings is read out": async ({ page }) => {
    await openHealth(page);
    await waitForTitle(page, "rhebok works");
    await has(page, `${EMBED} [role=status]`, "The last test took 42 ms");
  },

  "embeddings of this computer that cannot start lead to the place that sets them up": async ({ page }) => {
    const local = { ...PROCESS, server: null, files: "missing", process: "process not running" };
    await openHealth(page, { "/api/install": install(ALL_FINE, { embed: LOCAL }), "/api/embed/local": local, "/api/embed/test": REFUSES });
    await waitForTitle(page, "1 thing needs your attention");
    await clickButton(page, "Change it in Settings");
    await page.waitForSelector("[data-testid=settings]");
    await new Promise((resolve) => setTimeout(resolve, 500));
    assert((await text(page, "[data-testid=settings] h2")) === "Embedding", await text(page, "[data-testid=settings] h2"));
  },

  "after a connection Search does not trust what it knew about the agents": async ({ page }) => {
    const slow = gate();
    let isHeld = false;
    await openHealth(page, { "/api/install": install(ALL_BROKEN), "/api/agents": async (real) => { if (isHeld) await slow.held; return json(await real()); }, "/api/agents/connect": async () => json({ agent: claude, change: { files: [], backups: [], notes: [] } }) });
    const isBusy = (wanted) => page.waitForFunction((busy) => document.querySelector("main .tab:not([hidden]) [aria-busy]")?.getAttribute("aria-busy") === busy, { timeout: 10_000 }, wanted);
    await openTab(page, "Search");
    await isBusy("false");
    await openTab(page, "Health");
    isHeld = true;
    await pressKey(page, "Connect Claude Code");
    await waitForText(page, "Claude Code was connected already");
    await openTab(page, "Search");
    await isBusy("true");
    slow.open();
    await isBusy("false");
  },

  "a page that is not open does not ask for the progress": async ({ page }) => {
    let asked = 0;
    await openHealth(page, { "/api/progress": async () => { asked += 1; return json({ idle: true }); } });
    await waitForTitle(page, "rhebok works");
    await openTab(page, AWAY);
    await waitForTitle(page, AWAY);
    const before = asked;
    await new Promise((resolve) => setTimeout(resolve, 2500));
    assert(asked === before, `${asked - before} more`);
    await openTab(page, "Health");
    await waitForTitle(page, "rhebok works");
    assert(asked > before, "and it asks again when it is open");
  },

  "Copy gives the whole path and the whole command": async ({ page }) => {
    await openHealth(page, { "/api/install": install(ALL_BROKEN), "/api/stats": stats({ skipped: [LOCKED] }) });
    await page.evaluate(() => {
      window.copied = [];
      Object.defineProperty(navigator, "clipboard", { value: { writeText: async (words) => { window.copied.push(words); } } });
    });
    await clickButton(page, "Copy the command that repairs “Installed program”");
    await clickButton(page, "Show 1 file: Could not be read");
    await clickButton(page, "Copy the path of ~/notes/locked.md");
    const copied = await page.evaluate(() => window.copied);
    assert(copied.join("\n") === `${INSTALL}\n${LOCKED.path}`, copied.join("\n"));
  },

  "paths in the details of a check look like paths": async ({ page }) => {
    await openHealth(page, { "/api/install": { ...install(ALL_BROKEN), exe: "/Users/anna/work/rhebok/target/debug/rhebok" } });
    await waitForTitle(page, "5 things need your attention");
    const paths = await page.$$eval("[data-check=binary] .health-words code", (all) => all.map((el) => el.innerText));
    assert(paths.join() === `/Users/anna/work/rhebok/target/debug/rhebok,${ROOT}/bin/rhebok`, paths.join("; "));
  },

  "measurements of the index as it is now are not called old": async ({ page }) => {
    await openHealth(page, { "/api/stats": stats(MEASURED) });
    await page.waitForSelector("[data-tier=fast]");
    assert((await page.$("[data-testid=bench-stale]")) === null, "nothing changed since then");
  },

  "a phone shows which quality is used for what, without a scroll sideways": async ({ page }) => {
    await openHealth(page, { "/api/stats": stats(MEASURED) });
    await page.waitForSelector(FINDS);
    const { width, height } = page.viewport();
    await page.setViewport({ width: 390, height: 844 });
    const right = await page.$eval("[data-tier=thorough]", (row) => {
      const words = [...row.querySelectorAll("td *")].find((el) => el.textContent.trim() === "for the search tool");
      return words ? words.getBoundingClientRect().right : null;
    });
    assert(right !== null && right <= 390, `the words end at ${right} px`);
    const hidden = await page.$eval(`${FINDS} .base-scroll`, (el) => el.scrollWidth - el.clientWidth);
    assert(hidden === 0, `${hidden} px of the numbers are outside the window`);
    await page.setViewport({ width, height });
  },

  "a quality that is chosen is read out": async ({ page }) => {
    await openHealth(page, { "/api/stats": stats(MEASURED) });
    await pressKey(page, "Show the quality exhaustive");
    await waitForWords(page, "[data-testid=tier-detail] [role=status]", "Half of the searches took at most 260 ms");
  },

  "while the filter shows the files, no button says that it hides them": async ({ page }) => {
    await openHealth(page, { "/api/stats": stats({ skipped: SKIPPED_FILES }) });
    await page.waitForSelector(SKIPPED);
    await page.type(`${SKIPPED} input[type=search]`, "locked");
    await has(page, "[data-skip-group=unreadable]", "~/notes/locked.md");
    await has(page, "[data-skip-group=unreadable]", "1 file");
    await waitForWords(page, `${SKIPPED} > [role=status].base-note`, "1 of 65 files");
    await lacks(page, "[data-skip-group=unreadable]", "Hide 1 file");
  },

  "what an entry hides is never said of another entry": async ({ page }) => {
    const slow = gate();
    await openHealth(page, { "/api/stats": stats({ skipped: [LOCKED] }), "/api/ignore/preview": async (_, request) => {
      if (new URL(request.url()).searchParams.get("pattern") !== "~/notes/locked.md") await slow.held;
      return json({ error: null, matches: 1, of: 1, sample: [] });
    } });
    await clickButton(page, "Ignore it: Could not be read");
    await waitForText(page, "This hides 1 of the 1 skipped file listed here.");
    await page.type("input[aria-label='Name, path or pattern to ignore']", "x");
    await lacks(page, "[data-testid=ignore-preview]", "This hides 1 of");
    slow.open();
    await waitForText(page, "This hides 1 of the 1 skipped file listed here.");
  },

  "config.toml that changes all the time stops the ignore list, and the words say why": async ({ page }) => {
    let saves = 0;
    await openHealth(page, { "/api/stats": stats({ skipped: [LOCKED] }), "/api/config": async (real, request) => {
      if (request.method() !== "POST") return json(await real());
      saves += 1;
      return json({ error: "changed", etag: String(saves) }, 409);
    } });
    await clickButton(page, "Ignore it: Could not be read");
    await pressKey(page, "Add to the ignore list");
    await waitForWords(page, "[data-testid=ignore-editor] [role=alert]", "Something else changed config.toml at the same time. Try again.");
    assert(saves === 2, `it tried twice: ${saves}`);
    assert((await focused(page)) === "Add to the ignore list", `the keyboard stays: ${await focused(page)}`);
  },

  "very long paths, Arabic names and 200 files fit, also with large text": async ({ page }) => {
    const skipped = [LONG, ARABIC].map((path) => skip(path, "unreadable", "Permission denied (os error 13)", { kind: "PermissionDenied", os_error: 13 }));
    skipped.push(...Array.from({ length: 200 }, (_, i) => skip(`${PROJECT}/session-${i}.jsonl`, "empty", "empty transcript")));
    await openHealth(page, { "/api/stats": stats({ ...MEASURED, skipped }), "/api/install": install(ALL_BROKEN) });
    await page.waitForSelector(SKIPPED);
    await clickButton(page, "Show 2 files: Could not be read");
    await page.click("[data-skip-group=unreadable] .health-open");
    await clickButton(page, "Ignore all 200: Empty sessions");
    await clickButton(page, "Show 200 files: Empty sessions");
    await clickButton(page, "Show all 200 files: Empty sessions");
    assert((await page.$$eval("[data-skip-group=empty] .health-file", (all) => all.length)) === 200, "all are there");
    await assertPlain(page, "Health with long paths", { widths: [320, 1400] });
    await page.evaluate(() => { document.documentElement.style.fontSize = "32px"; });
    await assertPlain(page, "Health with long paths and large text", { widths: [320] });
    const aligned = await page.$$eval(".health .text-button", (all) => all.filter((el) => el.checkVisibility() && getComputedStyle(el).textAlign !== "left").map((el) => el.innerText));
    assert(aligned.length === 0, `words of more lines start at the left: ${aligned}`);
  },

  "the keyboard reaches every control, and each one shows that it is there": async ({ page }) => {
    await openHealth(page, { "/api/install": install(ALL_BROKEN), "/api/embed/test": REFUSES, "/api/version": version(NEWER), "/api/stats": stats({ ...MEASURED, skipped: [LOCKED] }) });
    await waitForTitle(page, "6 things need your attention");
    await clickButton(page, "Show 1 file: Could not be read");
    const wanted = await page.$$eval(".health button, .health a, .health input", (all) => all.length);
    await page.focus(".health button");
    await page.keyboard.press("Tab");
    await page.keyboard.down("Shift");
    await page.keyboard.press("Tab");
    await page.keyboard.up("Shift");
    const reached = new Set();
    const unseen = [];
    for (let i = 0; i < wanted + 5; i++) {
      const stop = await page.evaluate(() => {
        const el = document.activeElement;
        if (!el.closest(".health")) return null;
        el.dataset.stop ??= String(document.querySelectorAll("[data-stop]").length);
        const { outlineStyle, outlineWidth } = getComputedStyle(el);
        return { id: el.dataset.stop, name: el.innerText || el.outerHTML.slice(0, 60), shows: outlineStyle !== "none" && parseFloat(outlineWidth) >= 1 };
      });
      if (!stop) break;
      reached.add(stop.id);
      if (!stop.shows) unseen.push(stop.name);
      await page.keyboard.press("Tab");
    }
    assert(unseen.length === 0, `the focus does not show on ${unseen}`);
    assert(reached.size === wanted, `${reached.size} of ${wanted} controls`);
    await has(page, EMBED, "No answer");
  },
};
