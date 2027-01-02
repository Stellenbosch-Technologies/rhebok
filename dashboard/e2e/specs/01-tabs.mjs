import { assert, clickButton, openTab, reloadPage, searchFor, waitForText } from "../helpers.mjs";

export const tests = {
  "the cover has its drawing, the menu says where you are, and the keyboard shows where it is": async ({ page }) => {
    await openTab(page, "Memories");
    await waitForText(page, "New memory");
    const seen = await page.evaluate(() => ({
      drawing: document.querySelectorAll(".base-side-art svg path").length,
      current: [...document.querySelectorAll("nav [aria-current=page]")].map((el) => el.innerText),
    }));
    assert(seen.drawing > 0, "the drawing of the cover is empty");
    assert(seen.current.join() === "Memories", `the menu marks the open page: ${seen.current}`);
    await openTab(page, "Search");
    await page.keyboard.press("Tab");
    const ring = await page.evaluate(() => {
      const { outlineStyle, outlineWidth } = getComputedStyle(document.activeElement);
      return { style: outlineStyle, width: parseFloat(outlineWidth) };
    });
    assert(ring.style !== "none" && ring.width >= 2, `the focus has a ring: ${JSON.stringify(ring)}`);
  },

  "the foot of the page counts the notes and their passages": async ({ page, sandbox }) => {
    const { documents, chunks } = await (await fetch(`${sandbox.url}/api/stats`)).json();
    assert(documents === sandbox.corpusDocuments() && chunks > documents, `the notes have more passages than notes: ${documents} and ${chunks}`);
    await waitForText(page, `${documents} notes with ${chunks} passages`);
  },

  "graph renders a canvas": async ({ page }) => {
    await openTab(page, "Graph");
    await page.waitForSelector("canvas", { timeout: 10_000 });
  },

  "search finds the note that answers": async ({ page }) => {
    await searchFor(page, "how often do I feed the sourdough starter");
    const first = await page.$eval("[data-hit]", (el) => el.innerText);
    assert(first.startsWith("Sourdough starter"), `the note that answers is not the first one:\n${first}`);
  },

  "health shows how many notes there are": async ({ page, sandbox }) => {
    await openTab(page, "Health");
    const tile = await page.waitForSelector("[data-testid=documents]", { timeout: 10_000 });
    const text = await tile.evaluate((el) => el.innerText);
    const expected = sandbox.corpusDocuments();
    assert(text.startsWith(`${expected} notes with `) && text.includes(" passages"), `expected ${expected} notes on Health, got:\n${text}`);
  },

  "health opens the memories tab": async ({ page }) => {
    await openTab(page, "Health");
    await clickButton(page, "Open Memories", "data-testid='memory-panel'");
    await waitForText(page, "New memory");
    await openTab(page, "Health");
  },

  "health lists the install problems of an uninstalled build": async ({ page }) => {
    await openTab(page, "Health");
    await page.waitForSelector("[data-testid=install-card] [data-check=binary]", { timeout: 20_000 });
    const card = await page.$eval("[data-testid=install-card]", (el) => el.innerText);
    for (const check of ["Installed program", "Plugin files"]) {
      assert(card.includes(check), `“What to repair” does not list ${check}:\n${card}`);
    }
    const title = await page.$eval("main .tab:not([hidden]) h1", (el) => el.innerText);
    const rows = await page.$$eval("[data-testid=install-card] .rows > li", (all) => all.length);
    assert(title === `${rows} things need your attention`, `the title counts ${rows} rows: ${title}`);
    assert(card.includes(" install"), `no install command offered:\n${card}`);
    await page.waitForFunction(
      () => document.querySelector("[data-testid=embed-line]")?.innerText.includes("The last test took "),
      { timeout: 20_000 },
    );
  },

  "a config error on health opens the settings field it names": async ({ page, sandbox }) => {
    sandbox.writeConfig("\n[hook]\nthreshold = 2\n");
    try {
      await reloadPage(page);
      await openTab(page, "Health");
      await clickButton(page, "Open hook.threshold in Settings", "data-config-error='hook.threshold'");
      await page.waitForFunction(
        () => document.getElementById("field-hook-threshold")?.classList.contains("ring-2"),
        { timeout: 10_000 },
      );
      await waitForText(page, "Retrieval");
    } finally {
      sandbox.writeConfig();
    }
  },
};
