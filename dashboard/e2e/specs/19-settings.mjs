import { join } from "node:path";
import { assert, clickButton, waitForText } from "../helpers.mjs";
import { changed, openSection, saveSettings, typeInto } from "../harbour.mjs";
import { assertPlain } from "../measure.mjs";
import { BAR, checked, fieldText, gone, json, onSave, openWith, press, pressKeyOn, SECTIONS, spoken, textOf, valueOf, waitForFocus, waitForValue } from "../settings-page.mjs";

export const fresh = true;
export const allowErrors = [/status of 409/, /status of 422/, /status of 500/, /status of 503/];

export const tests = {
  "each section stands plainly on every width": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Sources");
    for (const section of SECTIONS) {
      await openSection(page, section);
      const current = await page.$$eval("[data-testid=settings] nav [aria-current=page]", (all) => all.map((el) => el.innerText.trim()));
      assert(current.join() === section, `the list marks ${current}, not ${section}`);
      const marker = await page.$eval("[data-testid=settings] nav [aria-current=page]", (el) => getComputedStyle(el).boxShadow);
      assert(marker.includes("3px 0px 0px 0px inset"), `a line at the side marks ${section}: ${marker}`);
      await assertPlain(page, `the section ${section}`);
    }
  },

  "the page says what a change does and where the settings stand": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Sources");
    await waitForText(page, "Nothing needs a restart. Most changes count from your next prompt on.");
    assert((await textOf(page, ".settings-file")) === `These settings stand in ${sandbox.configPath}.`, await textOf(page, ".settings-file"));
    await page.setViewport({ width: 390, height: 844 });
    const [tabs, file, last] = await page.evaluate(() => [".settings-sections", ".settings-file", ".settings-group:last-of-type"].map((s) => document.querySelector(s).getBoundingClientRect().top));
    assert(tabs < last && last < file, `narrow: the tabs at ${tabs}, the last part at ${last}, the path at ${file}`);
    await openSection(page, "Advanced");
    const isShown = await page.$eval("nav.settings-sections [aria-current]", (el) => el.getBoundingClientRect().right <= innerWidth && el.getBoundingClientRect().left >= 0);
    assert(isShown, "the open tab is scrolled into the window");
  },

  "the strip of sections follows the keyboard, forwards and backwards": async ({ page, sandbox }) => {
    await page.setViewport({ width: 375, height: 667 });
    await openWith(page, sandbox, "Sources");
    const strip = "nav.settings-sections";
    const seen = () => page.$eval(strip, (nav) => {
      const [room, at] = [nav.getBoundingClientRect(), document.activeElement.getBoundingClientRect()];
      return { name: document.activeElement.innerText, isIn: nav.contains(document.activeElement), isWhole: at.left >= room.left - 1 && at.right <= room.right + 1 };
    });
    const names = await page.$$eval(`${strip} button`, (all) => all.map((el) => el.innerText));
    await page.focus(`${strip} button`);
    for (const way of ["forwards", "backwards"]) {
      for (let i = 1; i < names.length; i++) {
        if (way === "backwards") await page.keyboard.down("Shift");
        await page.keyboard.press("Tab");
        if (way === "backwards") await page.keyboard.up("Shift");
        const { name, isIn, isWhole } = await seen();
        assert(isIn && isWhole, `${way}, at “${name}”: in the strip ${isIn}, in view ${isWhole}`);
      }
    }
  },

  "a changed field says so, gives its default and goes back to it": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Retrieval");
    assert(!(await fieldText(page, "hook.threshold")).includes("Reset"), "a default needs no way back");
    await typeInto(page, "hook.threshold", "0.4");
    await checked(page);
    const changedField = await fieldText(page, "hook.threshold");
    assert(changedField.includes("Changed") && changedField.includes("Default: 0.66") && changedField.includes("Reset to the default"), changedField);
    assert((await textOf(page, ".settings-sections [aria-current]")) === "Retrieval , 1 unsaved change", await textOf(page, ".settings-sections [aria-current]"));
    assert((await spoken(page)) === "1 unsaved change.", await spoken(page));
    await assertPlain(page, "a changed field");
    await pressKeyOn(page, "Reset to the default", "//*[@data-path='hook.threshold']");
    await gone(page, BAR);
    await waitForValue(page, "hook.threshold", "0.66");
    await waitForFocus(page, "[data-path='hook.threshold']", "after the reset");
  },

  "the slider and the number show the same relevance": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Retrieval");
    await page.focus("[data-path='hook.threshold'] input[type=range]");
    await page.keyboard.press("ArrowRight");
    await waitForValue(page, "hook.threshold", "0.67");
  },

  "a value that cannot be saved is explained, and the bar leads back to it": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Retrieval");
    await typeInto(page, "hook.threshold", "3");
    await waitForText(page, "Must be between 0 and 1");
    await checked(page);
    assert((await page.$eval("input[name='hook.threshold']", (el) => el.getAttribute("aria-invalid"))) === "true", "the field is marked as wrong");
    assert((await spoken(page)).includes("1 problem before you can save."), await spoken(page));
    assert((await textOf(page, ".settings-sections [aria-current]")) === "Retrieval , 1 problem , 1 unsaved change", await textOf(page, ".settings-sections [aria-current]"));
    await assertPlain(page, "a value that cannot be saved");
    await openSection(page, "Memory");
    await pressKeyOn(page, "Go to the problem");
    await waitForFocus(page, "input[name='hook.threshold']", "after “Go to the problem”");
    assert((await textOf(page, "[data-testid=settings] h2")) === "Retrieval", "the section with the problem is open");
  },

  "the preview names each change, leads to its field and goes back": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Retrieval", { config: "\n[mcp]\nmax_tokens = 1234\n" });
    await page.$eval("input[name='hook.quality'][value='2']", (el) => el.click());
    await pressKeyOn(page, "Reset to the default", "//*[@data-path='mcp.max_tokens']");
    await checked(page);
    await pressKeyOn(page, "Save", `//*[@data-testid='save-bar']`);
    await waitForFocus(page, "[data-testid=diff-preview] h2", "in the preview");
    const rows = await page.$$eval("[data-testid=diff-preview] li", (all) => all.map((el) => el.innerText.replace(/\s+/g, " ")));
    assert(rows[0] === "Quality, prompt hook hook.quality Now: 1, fast, the default New: 2, balanced", rows[0]);
    assert(rows[1] === "Max tokens, searches by your agent mcp.max_tokens Now: 1234 New: 4000, the default", rows[1]);
    await assertPlain(page, "the preview");
    await pressKeyOn(page, "Back");
    await gone(page, "[data-testid=diff-preview]");
    await waitForFocus(page, `${BAR} .base-button-main`, "after Back");
    await pressKeyOn(page, "Save", `//*[@data-testid='save-bar']`);
    await openSection(page, "Memory");
    await pressKeyOn(page, "Quality, prompt hook");
    await waitForFocus(page, "input[name='hook.quality'][value='2']", "after a row of the preview");
  },

  "a save says when it counts and gives the keyboard back to the field": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Retrieval");
    await typeInto(page, "hook.max_tokens", "900");
    await saveSettings(page);
    await waitForText(page, "It counts from your next prompt on.");
    assert((await spoken(page)) === `Saved in ${sandbox.configPath}. It counts from your next prompt on.`, await spoken(page));
    await waitForFocus(page, "[data-path='hook.max_tokens']", "after the save");
    const [field, message] = await page.evaluate(() => [document.activeElement.getBoundingClientRect().bottom, document.querySelector("[data-testid=settings-notice]").getBoundingClientRect().top]);
    assert(field <= message, `the message at ${message} covers the field that ends at ${field}`);
    await assertPlain(page, "saved settings");
    await pressKeyOn(page, "Close this message");
    await gone(page, "[data-testid=settings-notice]");
    await waitForFocus(page, "[data-path='hook.max_tokens']", "after the message is closed");
  },

  "Discard brings the saved settings back": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Retrieval");
    await typeInto(page, "hook.max_tokens", "900");
    await pressKeyOn(page, "Discard");
    await gone(page, BAR);
    await waitForValue(page, "hook.max_tokens", "1500");
    await waitForFocus(page, "[data-path='hook.max_tokens']", "after Discard");
  },

  "while rhebok saves nothing can be changed, and a save that fails keeps the changes": async ({ page, sandbox }) => {
    let answer;
    const waiting = new Promise((resolve) => (answer = resolve));
    await openWith(page, sandbox, "Retrieval", { answers: { "/api/config": onSave(async () => { await waiting; return json({ error: "The disk is full." }, 500); }) } });
    await typeInto(page, "hook.max_tokens", "900");
    await checked(page);
    await clickButton(page, "Save", "data-testid='save-bar'");
    await pressKeyOn(page, "Write config.toml");
    await waitForText(page, "Saving…");
    const open = await page.$$eval(".settings-section :is(input, select, textarea)", (all) => all.filter((el) => !el.matches(":disabled")).length);
    assert(open === 0, `${open} fields can be changed while rhebok saves`);
    assert((await spoken(page)).includes("You cannot change them until that is done."), await spoken(page));
    await assertPlain(page, "a save that runs", { widths: [390, 1400] });
    answer();
    await waitForText(page, "The disk is full.");
    assert((await textOf(page, "[data-testid=settings-notice]")).includes("Nothing is saved"), "the bar says that nothing is saved");
    assert((await valueOf(page, "input[name='hook.max_tokens']")) === "900", "the change is still there");
    await waitForFocus(page, `${BAR} .base-button-main`, "after a save that failed");
    await assertPlain(page, "a save that failed");
  },

  "a save that rhebok refuses names the field": async ({ page, sandbox }) => {
    const refusal = { error: "The file was not written.", errors: [{ path: "hook.max_tokens", message: "is too small for one note", line: null }] };
    await openWith(page, sandbox, "Retrieval", { answers: { "/api/config": onSave(async () => json(refusal, 422)) } });
    await typeInto(page, "hook.max_tokens", "900");
    await checked(page);
    await clickButton(page, "Save", "data-testid='save-bar'");
    await pressKeyOn(page, "Write config.toml");
    await waitForText(page, "The file was not written.");
    assert((await fieldText(page, "hook.max_tokens")).includes("Is too small for one note"), await fieldText(page, "hook.max_tokens"));
    await waitForFocus(page, ".settings-fix", "after a refusal");
    await assertPlain(page, "a save that was refused");
  },
};
