import { assert, clickButton, openTab, reloadPage, waitForText } from "../helpers.mjs";
import { answerInstead, indexHarbour, openSection, typeInto } from "../harbour.mjs";
import { assertPlain } from "../measure.mjs";
import { always, BAR, checked, fieldText, gone, json, onRead, onSave, openWith, press, pressKeyOn, textOf, valueOf, waitForFocus, waitForValue } from "../settings-page.mjs";

export const fresh = true;
export const allowErrors = [/50[0-9]/, /409/, /422/, /Failed to load resource/, /ERR_/];

const MAX = "input[name='hook.max_tokens']";
const MAIN = `${BAR} .base-button-main`;
const FAR = `/Users/somebody/${"a-very-long-folder-name-without-an-end/".repeat(6)}notes`;
const ARABIC = "/Users/somebody/ملاحظات/الميناء القديم/سجل السفن";

function gate() {
  let open;
  const opened = new Promise((done) => (open = done));
  return { open, opened };
}

async function changeMax(page, value = "900") {
  await typeInto(page, "hook.max_tokens", value);
  await checked(page);
}

async function writeIt(page) {
  await clickButton(page, "Save", "data-testid='save-bar'");
  await pressKeyOn(page, "Write config.toml");
}

const waitForNews = (page, words) =>
  page.waitForFunction((w) => document.querySelector(".settings > [role=status]")?.innerText.includes(w), { timeout: 10_000 }, words);

const problem = (path, message) => ({ path, message, line: 1 });

export const tests = {
  "after another model is saved the page says that searches fail, and they do": async ({ page, sandbox }) => {
    sandbox.writeConfig();
    await indexHarbour(sandbox);
    await openWith(page, sandbox, "Embedding");
    await page.select("select[name='embed.prefix_scheme']", "plain");
    await checked(page);
    await page.waitForSelector("[data-testid=reindex-warning]");
    await clickButton(page, "Save", "data-testid='save-bar'");
    await waitForText(page, "needs a full re-index");
    await pressKeyOn(page, "Write config.toml");
    const notice = "[data-testid=settings-notice]";
    await page.waitForSelector(notice);
    assert((await textOf(page, notice)).includes("searches fail"), await textOf(page, notice));
    const search = async () => (await fetch(`${sandbox.url}/api/search?q=pilot`)).json();
    const refused = await search();
    assert(refused.error?.includes("--reindex"), `a search on the old index fails: ${JSON.stringify(refused).slice(0, 200)}`);
    await assertPlain(page, "the index must be built again");
    await pressKeyOn(page, "Start full re-index");
    await waitForText(page, "The index is built again");
    assert(!(await textOf(page, notice)).includes("must be built"), await textOf(page, notice));
    await page.waitForFunction(() => document.activeElement !== document.body, { timeout: 5_000 });
    assert(!(await search()).error, "a search works again");
  },

  "an index run that began before another model was saved does not count as the full re-index": async ({ page, sandbox }) => {
    const notice = "[data-testid=settings-notice]";
    let run = null;
    let posts = 0;
    await openWith(page, sandbox, "Embedding", { answers: {
      "/api/progress": always({ idle: true }),
      "/api/index": async (_, request) => {
        if (request.method() !== "POST") return json({ run });
        posts += 1;
        run = { pid: posts, reindex: JSON.parse(request.postData() || "{}").reindex ?? true, finished: false, ok: null, code: null, log: "/tmp/index.log" };
        return json({ pid: run.pid, reindex: run.reindex }, 202);
      },
    } });
    const saveModel = async (model) => {
      await page.select("select[name='embed.choice']", model);
      await checked(page);
      await writeIt(page);
      await gone(page, BAR);
    };
    const end = () => (run = { ...run, finished: true, ok: true, code: 0 });
    await saveModel("gemma");
    await pressKeyOn(page, "Start full re-index");
    await waitForText(page, "Preparing…");
    await saveModel("qwen3");
    end();
    await page.waitForFunction((s) => !document.querySelector(s).innerText.includes("Preparing"), { timeout: 10_000 }, notice);
    const words = await textOf(page, notice);
    assert(words.includes("must be built again") && !words.includes("finished"), words);
    await pressKeyOn(page, "Start full re-index");
    await waitForText(page, "Preparing…");
    await page.select("select[name='embed.choice']", "gemma");
    await page.$eval("[data-testid=settings-rebuilt][role=status]", (el) => {
      window.said = [];
      new MutationObserver(() => window.said.push(el.innerText)).observe(el, { childList: true, characterData: true, subtree: true });
    });
    end();
    await waitForText(page, "The index is built again");
    await page.select("select[name='embed.choice']", "qwen3");
    await gone(page, BAR);
    await page.select("select[name='embed.choice']", "gemma");
    await page.waitForSelector(BAR);
    const said = await page.evaluate(() => window.said);
    assert(said.length === 1 && said[0].startsWith("The index is built again."), `the end is said once: ${JSON.stringify(said)}`);
    assert(posts === 2, `asked ${posts} times`);
  },

  "a model that goes there and back needs no re-index": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Embedding");
    await page.select("select[name='embed.choice']", "gemma");
    await page.waitForSelector("[data-testid=reindex-warning]");
    await page.select("select[name='embed.choice']", "qwen3");
    await gone(page, "[data-testid=reindex-warning]");
    const words = await textOf(page, "[data-testid=embed-choice]");
    assert(words.includes("runs on any recent Ollama"), `what the model is good for: ${words}`);
  },

  "a save says from when it counts": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Documents");
    await typeInto(page, "pdf.dpi", "250");
    await checked(page);
    await writeIt(page);
    await waitForText(page, "It counts from the next index run on.");
  },

  "a second try that fails keeps the keyboard on the page": async ({ page }) => {
    let answer = json({ error: "the disk is asleep" }, 500);
    await answerInstead(page, { "/api/config": async (real) => answer ?? json(await real()) });
    await reloadPage(page);
    await openTab(page, "Settings");
    await waitForText(page, "could not read your settings");
    await pressKeyOn(page, "Try again");
    await page.waitForFunction(() => document.activeElement?.innerText === "Try again", { timeout: 5_000 });
    answer = null;
    await page.keyboard.press("Enter");
    await waitForFocus(page, ".settings-section > h2", "after the settings came");
    const ring = await page.evaluate(() => getComputedStyle(document.activeElement).outlineStyle);
    assert(ring !== "none", "a person with a keyboard sees where they are");
  },

  "a failure to read the settings again stands in one alert": async ({ page, sandbox }) => {
    let isBroken = false;
    await openWith(page, sandbox, "Retrieval", { answers: { "/api/config": async (real) => (isBroken ? json({ error: "no config" }, 500) : json(await real())) } });
    isBroken = true;
    await openTab(page, "Memories");
    await openTab(page, "Settings");
    await waitForText(page, "rhebok could not read your settings again");
    const around = await page.evaluate(() => {
      const notice = [...document.querySelectorAll("[data-testid=settings] .base-notice")].find((el) => el.innerText.includes("could not read your settings again"));
      let alerts = 0;
      for (let el = notice; el; el = el.parentElement) alerts += el.getAttribute("role") === "alert" ? 1 : 0;
      return alerts;
    });
    assert(around === 1, `the message stands in ${around} alerts`);
  },

  "a conflict goes away with the last change, and the page shows the new file": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Retrieval");
    await changeMax(page);
    sandbox.writeConfig("\n[hook]\nmax_tokens = 1111\n");
    await writeIt(page);
    await page.waitForSelector("[data-testid=conflict]");
    await pressKeyOn(page, "Reset to the default", "//*[@data-path='hook.max_tokens']");
    await gone(page, BAR);
    await waitForValue(page, "hook.max_tokens", "1111");
    await typeInto(page, "mcp.max_tokens", "900");
    await checked(page);
    assert(!(await page.$("[data-testid=conflict]")), "the answered question does not come back");
  },

  "while the file is read again nothing can be changed, and the keyboard waits in the bar": async ({ page, sandbox }) => {
    let wait = null;
    await openWith(page, sandbox, "Retrieval", {
      answers: {
        "/api/config": async (real, request) => {
          if (request.method() === "POST") return json({ error: "changed", etag: "other" }, 409);
          await wait?.opened;
          return json(await real());
        },
      },
    });
    await changeMax(page);
    await writeIt(page);
    await page.waitForSelector("[data-testid=conflict]");
    const explained = await page.$eval("[data-testid=conflict] [role=alertdialog]", (el) => document.getElementById(el.getAttribute("aria-describedby"))?.innerText);
    assert(explained?.includes("When you keep your changes"), `a screen reader hears what the question means: ${explained}`);
    wait = gate();
    await pressKeyOn(page, "Read the file again");
    await waitForNews(page, "reads config.toml again");
    await waitForFocus(page, MAIN, "while the file is read");
    assert(await page.$eval("input[name='mcp.max_tokens']", (el) => el.disabled), "a change would be lost");
    await assertPlain(page, "the file is read again");
    wait.open();
    await gone(page, BAR);
    await waitForFocus(page, "[data-path='hook.max_tokens']", "after the file is read");
  },

  "a slow save keeps the keyboard and is sent once": async ({ page, sandbox }) => {
    const wait = gate();
    let sent = 0;
    await openWith(page, sandbox, "Retrieval", {
      answers: { "/api/config": onSave(async () => { sent += 1; await wait.opened; return json({ error: "the disk is full" }, 500); }) },
    });
    await changeMax(page);
    await writeIt(page);
    await page.keyboard.press("Enter");
    await waitForNews(page, "rhebok saves your settings");
    await waitForFocus(page, MAIN, "while rhebok saves");
    assert((await textOf(page, MAIN)) === "Saving…" && (await page.$eval(MAIN, (el) => el.getAttribute("aria-disabled"))) === "true", "the button says what happens");
    wait.open();
    await waitForText(page, "the disk is full");
    await waitForFocus(page, MAIN, "after the save failed");
    assert(sent === 1, `the save went out ${sent} times`);
  },

  "when rhebok does not answer the page says so in plain words": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Retrieval");
    await changeMax(page);
    await clickButton(page, "Save", "data-testid='save-bar'");
    await page.setOfflineMode(true);
    try {
      await pressKeyOn(page, "Write config.toml");
      await waitForNews(page, "rhebok does not answer");
      await openSection(page, "Embedding");
      await pressKeyOn(page, "Test connection");
      await page.waitForFunction(() => document.querySelector(".settings-test").innerText.includes("rhebok does not answer"), { timeout: 5_000 });
      assert(!(await page.$eval("[data-testid=settings]", (el) => el.innerText)).includes("Failed to fetch"), "no words of the browser");
    } finally {
      await page.setOfflineMode(false);
    }
  },

  "an endpoint that is refused after its section was left is still said": async ({ page, sandbox }) => {
    const wait = gate();
    await openWith(page, sandbox, "Embedding", {
      answers: { "/api/config/embed": async () => { await wait.opened; return json({ error: "no", errors: [problem("endpoint.url", "must start with http")] }, 422); } },
    });
    await press(page, "input[name='embed.place'][value=remote]");
    await typeInto(page, "endpoint.url", "ftp://harbour/v1");
    await pressKeyOn(page, "Save endpoint");
    await page.waitForFunction(() => document.querySelector("input[name='endpoint.url']").disabled, { timeout: 5_000 });
    assert((await page.evaluate(() => document.activeElement.innerText)) === "Save endpoint", "the keyboard stays on the button");
    await openSection(page, "Memory");
    wait.open();
    await page.waitForSelector("[data-testid=endpoint-not-saved]");
    assert((await textOf(page, "[data-testid=endpoint-not-saved]")).includes("Must start with http."), await textOf(page, "[data-testid=endpoint-not-saved]"));
    await assertPlain(page, "an endpoint is not saved");
    await pressKeyOn(page, "Close this message");
    await waitForFocus(page, ".settings-section > h2", "after the message is closed");
  },

  "while a token is removed the keyboard stands at the token": async ({ page, sandbox }) => {
    const wait = gate();
    await openWith(page, sandbox, "Embedding", {
      answers: {
        "/api/config": onRead((c) => ({ ...c, secrets: { ...c.secrets, "embed.token": "set" } })),
        "/api/config/embed": async () => { await wait.opened; return json({ error: "no", errors: [problem("embed.token", "cannot be removed now")] }, 422); },
      },
    });
    await press(page, "input[name='embed.place'][value=remote]");
    await pressKeyOn(page, "Remove the token");
    await pressKeyOn(page, "Remove it");
    await waitForFocus(page, "[data-path='embed.token']", "while the token is removed");
    wait.open();
    await waitForText(page, "Cannot be removed now");
    await waitForFocus(page, "[data-path='embed.token']", "after the answer");
  },

  "an older answer does not replace a newer one": async ({ page, sandbox }) => {
    const first = gate();
    let reads = 0;
    let isLate = false;
    await openWith(page, sandbox, "Retrieval", {
      answers: {
        "/api/config": async (real, request) => {
          if (request.method() === "POST") return json({ error: "changed", etag: "other" }, 409);
          const state = await real();
          if (!isLate) return json(state);
          reads += 1;
          const mine = reads;
          if (mine === 1) await first.opened;
          state.file.hook = { max_tokens: mine === 1 ? 1111 : 2222 };
          return json(state);
        },
      },
    });
    const conflict = async () => {
      await writeIt(page);
      await page.waitForSelector("[data-testid=conflict]");
    };
    await changeMax(page);
    await conflict();
    isLate = true;
    await pressKeyOn(page, "Reset to the default", "//*[@data-path='hook.max_tokens']");
    await gone(page, BAR);
    await typeInto(page, "mcp.max_tokens", "900");
    await checked(page);
    await conflict();
    await pressKeyOn(page, "Keep my changes");
    await waitForValue(page, "hook.max_tokens", "2222");
    first.open();
    await page.waitForNetworkIdle({ idleTime: 300 });
    assert((await valueOf(page, MAX)) === "2222", `the older answer stands there: ${await valueOf(page, MAX)}`);
  },

  "wrong values are explained in plain words": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Retrieval");
    const says = async (path, words) => {
      await page.waitForFunction((p, w) => document.querySelector(`[data-path="${p}"]`)?.innerText.includes(w), { timeout: 5_000 }, path, words).catch(async () => {
        throw new Error(`${path} should say “${words}”: ${await fieldText(page, path)}`);
      });
    };
    await typeInto(page, "hook.threshold", "0,5");
    await says("hook.threshold", "Must be a number, for example 0.5");
    await typeInto(page, "hook.max_tokens", "12.5");
    await says("hook.max_tokens", "Must be a whole number, 0 or more");
    await openSection(page, "Updates & backup");
    await press(page, "input[name='backup.enabled']");
    await says("backup.targets", "no place is chosen");
    await press(page, "input[name='backup.targets'][value=s3]");
    await says("backup.targets", "it has no settings yet");
    await typeInto(page, "backup.s3.bucket", "harbour");
    await says("backup.s3.region", "Must not be empty");
    await assertPlain(page, "wrong values");
  },

  "two hundred sources, long paths and thirty problems keep the page plain": async ({ page, sandbox }) => {
    const sources = [FAR, ARABIC, ...Array.from({ length: 198 }, (_, i) => `/Users/somebody/notes/project-${i}`)];
    await openWith(page, sandbox, "Sources", {
      answers: {
        "/api/config": onRead((c) => {
          c.file.sources = sources;
          c.effective.sources = sources;
          c.path = `${FAR}/config.toml`;
          c.errors = sources.slice(0, 30).map((s) => problem("sources", `\`${s}\` does not exist, and \`rhebok index\` refuses to run until it does`));
          return c;
        }),
        "/api/config/check": always({ errors: [], blocking: [] }),
      },
    });
    await assertPlain(page, "many sources", { widths: [320, 1000] });
    const list = "[data-testid=file-errors] li";
    assert((await page.$$(list)).length === 5, "the first problems are enough to start with");
    assert(!(await textOf(page, "[data-testid=file-errors]")).includes("`"), "a path stands in code, not in ticks");
    await pressKeyOn(page, "Show the other 25 problems");
    await waitForFocus(page, `${list}:nth-child(6)`, "after the rest is shown");
    assert((await page.$$(list)).length === 30, "all problems are shown");
    await pressKeyOn(page, "Remove", `//li[@data-item='${ARABIC}']`);
    await checked(page);
    await clickButton(page, "Save", "data-testid='save-bar'");
    await page.waitForSelector("[data-testid=diff-preview]");
    const preview = await textOf(page, "[data-testid=diff-preview]");
    assert(preview.includes("200 entries") && preview.includes("199 entries, without") && preview.includes(ARABIC) && !preview.includes("project-7"), `the preview tells what is different: ${preview.slice(0, 300)}`);
  },

  "the check of a plain page finds a wrong date anywhere in a text, and small grey words on every choice of widths": async ({ page }) => {
    const isRefused = async (words, says, widths) => {
      await page.evaluate((html) => (document.body.innerHTML = `<main><h1>Harbour</h1>${html}</main>`), words);
      const refusal = await assertPlain(page, "a page", widths && { widths }).then(() => "nothing", (e) => e.message);
      assert(refusal.includes(says), `it says ${refusal}`);
    };
    await isRefused("<p style='font-size: 16px'>This memory was saved by rhebok, from a past session on 12/31/2026</p>", "a date as in the United States");
    for (const widths of [undefined, [320, 1000], [320], [320, 1400]]) {
      await isRefused("<p style='font-size: 10px; color: #ddd; background: #fff'>small and grey</p>", "only 10 px", widths);
      await isRefused("<p style='font-size: 16px; color: #ddd; background: #fff'>large and grey</p>", ":1 (rgb", widths);
    }
  },

  "with text twice as large on a small phone the bar leaves room for the field": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Retrieval");
    await page.setViewport({ width: 320, height: 800 });
    await page.evaluate(() => (document.documentElement.style.fontSize = "32px"));
    await changeMax(page);
    await clickButton(page, "Save", "data-testid='save-bar'");
    await page.waitForSelector("[data-testid=diff-preview]");
    const box = await page.$eval(BAR, (el) => ({ top: el.getBoundingClientRect().top, bottom: el.getBoundingClientRect().bottom, wide: document.documentElement.scrollWidth <= innerWidth }));
    assert(box.top >= 800 * 0.35 && box.bottom <= 801 && box.wide, `the bar covers the page: ${JSON.stringify(box)}`);
    await pressKeyOn(page, "Back");
    await page.focus("input[name='mcp.max_tokens']");
    await page.evaluate(() => document.activeElement.scrollIntoView({ block: "nearest" }));
    const place = await page.evaluate((bar) => [document.activeElement.getBoundingClientRect().bottom, document.querySelector(bar).getBoundingClientRect().top], BAR);
    assert(place[0] <= place[1] + 1, `the bar covers the field: ${place}`);
  },
};
