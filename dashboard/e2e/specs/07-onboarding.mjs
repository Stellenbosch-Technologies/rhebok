import { readFileSync, writeFileSync } from "node:fs";
import { assert, clickButton, reloadPage, waitForText } from "../helpers.mjs";
import { FIELD, focused } from "../harbour.mjs";
import { assertPlain } from "../measure.mjs";

export const fresh = true;

async function setupShown(page) {
  await page.waitForSelector("[data-testid=onboarding]", { timeout: 20_000 });
}

async function setupGone(page) {
  await page.waitForFunction(
    () => !document.querySelector("[data-testid=onboarding]") && !document.body.innerText.includes("Loading…"),
    { timeout: 20_000 },
  );
}

const onThePage = (page) => page.evaluate(() => document.activeElement.tagName === "MAIN");

export const tests = {
  "skip setup returns to the tabs, stays skipped, and the graph can reopen it": async ({ page }) => {
    await setupShown(page);
    await assertPlain(page, "the first step of the setup");
    assert((await page.$("nav [aria-current]")) === null, "the menu marks no page during the setup");
    await clickButton(page, "Skip setup");
    await setupGone(page);
    await waitForText(page, "No notes are indexed yet");
    assert(await onThePage(page), `the focus is on the page after the setup: ${await focused(page)}`);
    await reloadPage(page);
    await setupGone(page);
    await waitForText(page, "No notes are indexed yet");
    await clickButton(page, "Open guided setup");
    await setupShown(page);
    assert(await onThePage(page), `the focus is in the setup: ${await focused(page)}`);
  },

  "a folder that is in the file twice goes out of the setup one at a time": async ({ page, sandbox }) => {
    const folders = [sandbox.corpus, sandbox.corpus, sandbox.root];
    writeFileSync(sandbox.configPath, `sources = ${JSON.stringify(folders)}\n`);
    await reloadPage(page);
    await clickButton(page, "Open guided setup");
    await setupShown(page);
    const rows = () => page.$$eval("[data-testid=setup-folders] [data-item]", (all) => all.map((el) => el.dataset.item));
    await page.waitForSelector(`[data-item='${sandbox.root}']`);
    await page.focus("[data-item] button");
    for (const left of [folders.slice(1), folders.slice(2)]) {
      await page.keyboard.press("Enter");
      await page.waitForFunction((n) => document.querySelectorAll("[data-testid=setup-folders] [data-item]").length <= n, {}, left.length);
      assert((await rows()).join() === left.join(), `the list: ${await rows()}`);
      assert((await focused(page)).replace(/\s+/g, " ") === `Remove ${left[0]}`, `the keyboard goes to the next folder: ${await focused(page)}`);
    }
    sandbox.writeConfig();
  },

  "setup picks a folder, connects cursor, indexes and lands on search": async ({ page, sandbox, snap }) => {
    await page.evaluate(() => window.localStorage.clear());
    sandbox.pretendInstalled(".cursor");
    sandbox.placeBinary();
    await reloadPage(page);
    await setupShown(page);
    await waitForText(page, "Pick folders");
    const input = await page.waitForSelector("input[aria-label='folder to index']");
    await input.type(sandbox.corpus);
    await clickButton(page, "Add folder");
    await page.waitForSelector(`[data-testid=setup-folders] [data-item='${sandbox.corpus}']`);
    assert((await focused(page)) === "folder to index", `the keyboard stays in the field: ${await focused(page)}`);
    await assertPlain(page, "the first step with a folder");
    await snap("1-folders");
    await clickButton(page, "Save and continue");
    await page.waitForSelector("[data-agent=cursor]", { timeout: 30_000 });
    assert((await focused(page)).replace(/\s+/g, " ") === "Step 2 of 3: Connect agents", `the title of the step has the focus: ${await focused(page)}`);
    const config = readFileSync(sandbox.configPath, "utf8");
    assert(config.includes(sandbox.corpus), `the folder was not saved:\n${config}`);

    await clickButton(page, "Connect", "data-agent='cursor'");
    await page.waitForFunction(
      () => document.querySelector("[data-agent=cursor] [data-testid=agent-status]")?.getAttribute("data-state") === "connected",
      { timeout: 20_000 },
    );
    await waitForText(page, "rhebok connected Cursor");
    await assertPlain(page, "the second step of the setup");
    await snap("2-agents");
    await clickButton(page, "Continue");
    await waitForText(page, "rhebok reads every file");
    assert((await page.$("[aria-current=step]").then((el) => el.evaluate((li) => li.innerText.replace(/\s+/g, " ")))) === "3 Index", "the list of steps shows the third one");
    await snap("3-index");

    await page.waitForSelector("[data-testid=suggested-query]", { timeout: 120_000 });
    await page.waitForSelector("[data-testid=search-summary]", { timeout: 30_000 });
    const query = await page.$eval("input[placeholder^='Search']", (el) => el.value);
    assert(/^what do my notes say about .+/.test(query), `the setup asks a question: ${query}`);
    assert(await page.$eval("[data-testid=suggested-query]", (el) => el.closest("[role=status]") !== null), "a screen reader hears where the question comes from");
    assert(await onThePage(page), `the focus is on the page: ${await focused(page)}`);
    await snap("4-search");
    await clickButton(page, "Close this message");
    assert((await focused(page)) === FIELD, `the focus goes to the field: ${await focused(page)}`);

    await reloadPage(page);
    await setupGone(page);
    await waitForText(page, `${sandbox.corpusDocuments()} notes with`);
  },
};
