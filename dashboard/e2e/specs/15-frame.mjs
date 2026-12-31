import { assert, clickButton, openStages, openTab, reloadPage, searchFor, waitForText } from "../helpers.mjs";
import { answerInstead, changed, FIELD, focused, HARBOUR, indexHarbour, openSection } from "../harbour.mjs";

export const fresh = true;

const MENU = "nav[aria-label=Dashboard]";
const PLACES = ["Graph", "Search", "Memories", "Integrations", "Health", "Settings"];

const boxOf = (page, selector) => page.$eval(selector, (el) => {
  const { top, right, bottom, left } = el.getBoundingClientRect();
  return { top: Math.round(top), right: Math.round(right), bottom: Math.round(bottom), left: Math.round(left) };
});

const settle = () => new Promise((resolve) => setTimeout(resolve, 200));

async function windowOf(page, width, height) {
  await page.setViewport({ width, height });
  await reloadPage(page);
}

async function changeASetting(page) {
  await page.waitForSelector("[role=switch]", { visible: true, timeout: 10_000 });
  await page.$eval("[role=switch]", (el) => el.click());
  await page.waitForSelector("[data-testid=save-bar]", { timeout: 5_000 });
}

const manyMemories = changed((answer) => ({
  ...answer,
  memories: Array.from({ length: 40 }, (_, i) => ({ ...answer.memories[0], id: `m${i}`, title: `Memory number ${i}`, text: `Memory number ${i} of the harbour` })),
}));

async function goWithTab(page, times, back = false) {
  const places = [];
  for (let i = 0; i < times; i++) {
    if (back) await page.keyboard.down("Shift");
    await page.keyboard.press("Tab");
    if (back) await page.keyboard.up("Shift");
    places.push(await page.evaluate(() => {
      const { top, bottom } = document.activeElement.getBoundingClientRect();
      return { name: (document.activeElement.getAttribute("aria-label") ?? document.activeElement.innerText).slice(0, 40), top: Math.round(top), bottom: Math.round(bottom), inMain: document.querySelector("main").contains(document.activeElement) };
    }));
  }
  return places.filter((place) => place.inMain);
}

export const tests = {
  "a tab is where you left it": async ({ page, sandbox }) => {
    await indexHarbour(sandbox);
    for (const [width, height, at] of [[1400, 700, 260], [800, 900, 500], [390, 800, 500]]) {
      await windowOf(page, width, height);
      await searchFor(page, HARBOUR);
      await openStages(page);
      await page.evaluate((y) => window.scrollTo(0, y), at);
      await openTab(page, "Memories");
      await waitForText(page, "New");
      await openTab(page, "Search");
      const now = await page.evaluate((field) => ({ y: window.scrollY, question: document.querySelector(`input[aria-label="${field}"]`).value }), FIELD);
      assert(now.y === at && now.question === HARBOUR, `the place and the question are kept at ${width} by ${height}: ${JSON.stringify(now)}`);
    }
  },

  "the menu stays when you scroll, and shows the page that is open": async ({ page }) => {
    for (const [width, height] of [[1440, 900], [800, 900], [390, 800]]) {
      await windowOf(page, width, height);
      await searchFor(page, HARBOUR);
      await openStages(page);
      await page.evaluate(() => window.scrollTo(0, 600));
      await settle();
      const menu = await boxOf(page, MENU);
      assert((await page.evaluate(() => window.scrollY)) > 100 && menu.top >= -8 && menu.bottom > 20 && menu.bottom <= height, `the menu is in the window at ${width}: ${JSON.stringify(menu)}`);
      if (width < 900) assert((await boxOf(page, "header")).bottom < 80, `only the menu stays at ${width}: ${JSON.stringify(await boxOf(page, "header"))}`);
      for (const place of ["Settings", "Search"]) {
        await openTab(page, place);
        await settle();
        const [item, room] = [await boxOf(page, `${MENU} [aria-current=page]`), await boxOf(page, MENU)];
        assert(item.left >= room.left && item.right <= room.right, `${place} is in view in the menu at ${width}: ${JSON.stringify({ item, room })}`);
      }
    }
  },

  "a press on an entry of the menu that is half in view opens it": async ({ page }) => {
    await windowOf(page, 375, 800);
    await openTab(page, "Search");
    await settle();
    const target = await page.evaluate((menu) => {
      const room = document.querySelector(menu).getBoundingClientRect();
      return [...document.querySelectorAll(`${menu} button`)].map((el) => ({ name: el.innerText, box: el.getBoundingClientRect() }))
        .filter(({ box }) => box.left < room.right && box.right > room.right)
        .map(({ name, box }) => ({ name, x: (box.left + room.right) / 2, y: (box.top + box.bottom) / 2 }))[0];
    }, MENU);
    assert(target, "no entry is half in view, so this window does not test it");
    await page.mouse.click(target.x, target.y);
    await settle();
    assert((await page.$eval(`${MENU} [aria-current=page]`, (el) => el.innerText)) === target.name, `“${target.name}” is open`);
  },

  "with the keyboard every entry of the menu comes into view": async ({ page }) => {
    await windowOf(page, 375, 800);
    await openTab(page, "Graph");
    await page.focus(`${MENU} button`);
    for (const place of PLACES.slice(1)) {
      await page.keyboard.press("Tab");
      const [item, room] = [await page.evaluate(() => { const { left, right } = document.activeElement.getBoundingClientRect(); return { name: document.activeElement.innerText, left, right }; }), await boxOf(page, MENU)];
      assert(item.name === place && item.left >= room.left && item.right <= room.right, `${place}: ${JSON.stringify({ item, room })}`);
    }
  },

  "in a low window the wheel reaches every page of the menu, and the drawing is never cut": async ({ page }) => {
    for (const height of [620, 480, 240]) {
      await windowOf(page, 1440, height);
      await openTab(page, "Search");
      await page.mouse.move(100, 100);
      await page.mouse.wheel({ deltaY: 600 });
      const lastIsInView = (menu) => {
        const { top, bottom } = [...document.querySelectorAll(`${menu} button`)].at(-1).getBoundingClientRect();
        return top >= 0 && bottom <= window.innerHeight;
      };
      await page.waitForFunction(lastIsInView, { timeout: 3_000 }, MENU).catch(() => {
        throw new Error(`the last page of the menu is out of reach at ${height}`);
      });
      const cut = await page.$eval(".base-side-art", (el) => el.checkVisibility() && el.getBoundingClientRect().bottom > window.innerHeight + 2);
      assert(!cut, `the drawing is cut at ${height}`);
    }
  },

  "the menu covers nothing that has the focus": async ({ page }) => {
    for (const [width, height] of [[390, 800], [800, 600]]) {
      await windowOf(page, width, height);
      await searchFor(page, HARBOUR);
      await openStages(page);
      const last = "[data-testid=vector-column] li:last-child .stage-name";
      await page.$eval(last, (el) => { el.focus(); window.scrollTo(0, el.getBoundingClientRect().top + window.scrollY - 60); });
      const count = await page.$$eval("[data-testid=vector-column] .stage-name", (all) => all.length);
      const places = await goWithTab(page, count - 1, true);
      const { bottom } = await boxOf(page, "header");
      const hidden = places.filter((place) => place.top < bottom);
      assert(places.length === count - 1 && hidden.length === 0, `the menu ends at ${bottom} at ${width} by ${height}, and covers ${JSON.stringify(hidden)}`);
    }
  },

  "after a click on plain words the scroll keys work, also when the page had the focus": async ({ page, sandbox }) => {
    sandbox.pretendInstalled(".codex");
    await windowOf(page, 1440, 700);
    await openTab(page, "Integrations");
    const link = await page.waitForSelector("[data-testid=sessions-line] button", { timeout: 20_000 });
    await link.focus();
    await page.keyboard.press("Enter");
    await page.waitForSelector("[data-testid=settings]");
    assert(await page.evaluate(() => document.activeElement.tagName === "MAIN"), `the page has the focus: ${await focused(page)}`);
    await openSection(page, "Retrieval");
    const scrolled = () => [...document.querySelectorAll("[data-testid=settings] *")].reduce((all, el) => all + el.scrollTop, window.scrollY);
    const from = await page.evaluate(scrolled);
    await (await page.$("[data-testid=settings] h2")).click();
    await page.keyboard.press("PageDown");
    await settle();
    assert((await page.evaluate(scrolled)) > from, "PageDown does nothing after a click on plain words");
  },

  "a click on the menu gives the page no focus of its own": async ({ page }) => {
    await windowOf(page, 1440, 900);
    await openTab(page, "Memories");
    await openTab(page, "Search");
    assert(!(await page.evaluate(() => document.querySelector("main").hasAttribute("tabindex"))), "a click on plain words would take the focus away from where you clicked");
  },

  "on paper the cover does not stand over the text": async ({ page }) => {
    await windowOf(page, 700, 900);
    await page.emulateMediaType("print");
    const position = await page.$eval("header", (el) => getComputedStyle(el).position);
    assert(position === "static", `the cover would come back on each page: ${position}`);
  },

  "the page takes the focus when what had it goes away": async ({ page }) => {
    await windowOf(page, 1440, 900);
    await openTab(page, "Health");
    await clickButton(page, "Open Memories", "data-testid='memory-panel'");
    await waitForText(page, "New");
    const at = await page.evaluate(() => document.activeElement.tagName);
    assert(at === "MAIN", `the focus is on the page: ${at}, ${await focused(page)}`);
    await page.keyboard.press("Tab");
    assert(await page.evaluate(() => document.querySelector("main .tab:not([hidden])").contains(document.activeElement)), `and goes on in it: ${await focused(page)}`);
  },

  "the save bar stays in the window and covers no field that has the focus": async ({ page }) => {
    for (const [width, height] of [[1440, 560], [800, 900], [390, 844]]) {
      await windowOf(page, width, height);
      await openSection(page, "Memory");
      await changeASetting(page);
      await page.evaluate(() => window.scrollTo(0, 0));
      const bar = await boxOf(page, "[data-testid=save-bar]");
      assert(bar.top > 0 && bar.bottom <= height, `the save bar is in the window at ${width} by ${height}: ${JSON.stringify(bar)}`);
      await page.focus("[data-testid=settings] nav button:last-of-type");
      const fields = await page.$$eval("[data-testid=settings] section :is(input, select, textarea, button), [data-testid=settings] [data-path] :is(input, select, textarea, button)", (all) => new Set(all).size);
      const covered = [];
      for (let i = 0; i < fields; i++) {
        await page.keyboard.press("Tab");
        const place = await page.evaluate(() => {
          const el = document.activeElement;
          const barNow = document.querySelector("[data-testid=save-bar]");
          if (!el.closest("[data-testid=settings]") || barNow.contains(el)) return null;
          const { top, bottom, left, right } = el.getBoundingClientRect();
          const over = barNow.getBoundingClientRect();
          return { name: el.getAttribute("aria-label") ?? el.innerText.slice(0, 30), covered: bottom > over.top + 1 && top < over.bottom && right > over.left && left < over.right };
        });
        if (place?.covered) covered.push(place.name);
      }
      assert(covered.length === 0, `the save bar covers at ${width} by ${height}: ${covered}`);
      await clickButton(page, "Discard");
    }
  },

  "an opened memory stands in the window, also when it is far down the list": async ({ page }) => {
    await answerInstead(page, { "/api/memories": manyMemories });
    for (const [width, height] of [[800, 900], [1440, 560], [1440, 900]]) {
      await windowOf(page, width, height);
      await openTab(page, "Memories");
      await waitForText(page, "Memory number 39");
      await page.evaluate(() => {
        const row = [...document.querySelectorAll("main button")].find((el) => el.innerText.includes("Memory number 39"));
        row.scrollIntoView({ block: "center" });
        row.click();
      });
      await page.waitForSelector(".stays-in-view", { timeout: 5_000 });
      await settle();
      const box = await boxOf(page, ".stays-in-view");
      assert(box.top > -60 && box.top < height / 2 && box.bottom > box.top + 100, `the memory is in the window at ${width} by ${height}: ${JSON.stringify(box)}`);
    }
  },

  "nothing of the graph stands over the menu": async ({ page }) => {
    await windowOf(page, 720, 450);
    await page.waitForSelector(".tab-graph canvas", { timeout: 10_000 });
    for (const y of [100, 159, 220]) {
      await page.evaluate((to) => window.scrollTo(0, to), y);
      await settle();
      const over = await page.evaluate((menu) => {
        const { top, bottom, left, right } = document.querySelector(menu).getBoundingClientRect();
        const found = new Set();
        for (let x = left + 4; x < right; x += 12) {
          for (let at = Math.max(top, 0) + 4; at < bottom - 2; at += 8) {
            const el = document.elementFromPoint(x, at);
            if (el && !el.closest("header")) found.add(`${el.tagName} ${el.className}`.slice(0, 60));
          }
        }
        return [...found];
      }, MENU);
      assert(over.length === 0, `over the menu after a scroll of ${y}: ${over.join(", ")}`);
    }
  },
};
