import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { assert, clickButton, openTab, reloadPage, waitForText } from "../helpers.mjs";
import { answerInstead, changed, openSection, saveSettings, typeInto } from "../harbour.mjs";
import { assertPlain } from "../measure.mjs";
import { always, BAR, checked, clickLabel, fieldText, gone, openWith, press, pressKeyOn, RAW, textOf, valueOf, waitForFocus, waitForValue } from "../settings-page.mjs";

export const fresh = true;
export const allowErrors = [/status of 409/, /status of 422/, /status of 500/, /status of 503/];

export const tests = {
  "without a config.toml the page says that the first save makes it": async ({ page, sandbox }) => {
    rmSync(sandbox.configPath, { force: true });
    await reloadPage(page);
    await openSection(page, "Sources");
    await waitForText(page, "This file is not there yet. The first Save makes it.");
    await waitForText(page, "Default: none");
    await assertPlain(page, "Settings without a config.toml");
  },

  "when the settings do not load the page says why, and a second try brings them": async ({ page, sandbox }) => {
    sandbox.writeConfig();
    await answerInstead(page, { "/api/config": always({ error: "asleep" }, 503) });
    await reloadPage(page);
    await openTab(page, "Settings");
    await waitForText(page, "rhebok could not read your settings");
    await assertPlain(page, "Settings that do not load");
    await answerInstead(page, { "/api/config": null });
    await page.$eval("[data-testid=settings] [role=alert] button, [data-testid=settings] .base-notice button", (el) => { el.focus(); el.click(); });
    await page.waitForSelector("[data-testid=settings] nav");
    await waitForFocus(page, "[data-testid=settings] h2", "after the second try");
  },

  "a file that changed outside is a question, and its answer can drop the changes": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Retrieval");
    await typeInto(page, "hook.max_tokens", "900");
    await checked(page);
    sandbox.writeConfig("\n[hook]\nmax_tokens = 1111\n");
    await clickButton(page, "Save", "data-testid='save-bar'");
    await pressKeyOn(page, "Write config.toml");
    await page.waitForSelector("[data-testid=conflict]");
    await waitForFocus(page, "[data-testid=conflict] button", "in the question");
    assert((await page.evaluate(() => document.activeElement.innerText)) === "Keep my changes", "the safe answer has the keyboard");
    await assertPlain(page, "a conflict");
    await pressKeyOn(page, "Read the file again and lose 1 unsaved change");
    await gone(page, BAR);
    await waitForValue(page, "hook.max_tokens", "1111");
    await waitForFocus(page, "[data-path='hook.max_tokens']", "after the answer");
  },

  "when the file cannot be read again the changes stay, and a second try brings it": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Retrieval");
    await typeInto(page, "hook.max_tokens", "900");
    await checked(page);
    sandbox.writeConfig("\n[hook]\nthreshold = 0.5\n");
    await clickButton(page, "Save", "data-testid='save-bar'");
    await pressKeyOn(page, "Write config.toml");
    await page.waitForSelector("[data-testid=conflict]");
    await answerInstead(page, { "/api/config": always({ error: "asleep" }, 500) });
    await pressKeyOn(page, "Keep my changes");
    await waitForText(page, "rhebok could not read your settings again");
    await waitForFocus(page, "[data-path='hook.max_tokens']", "after the answer");
    await assertPlain(page, "settings that cannot be read again");
    await answerInstead(page, { "/api/config": null });
    await pressKeyOn(page, "Try again");
    await waitForValue(page, "hook.threshold", "0.5");
    await waitForValue(page, "hook.max_tokens", "900");
    await waitForFocus(page, "[data-path='hook.max_tokens']", "after the second try");
  },

  "problems that stood in the file are listed with their lines and lead to their fields": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Sources", { config: "\n[hook]\nthreshold = 7\n" });
    const line = readFileSync(sandbox.configPath, "utf8").split("\n").findIndex((l) => l.startsWith("threshold")) + 1;
    const list = await textOf(page, "[data-testid=file-errors]");
    assert(list.includes("1 problem in config.toml") && list.includes("Lowest relevance, prompt hook hook.threshold") && list.includes(`on line ${line}`), list);
    assert(list.includes("You can still save other settings."), list);
    await assertPlain(page, "problems in the file");
    await pressKeyOn(page, "Lowest relevance, prompt hook");
    await waitForFocus(page, "input[name='hook.threshold']", "after a row of the problems");
    assert((await fieldText(page, "hook.threshold")).includes("(This was in config.toml before.)"), await fieldText(page, "hook.threshold"));
    await typeInto(page, "hook.max_tokens", "900");
    await saveSettings(page);
    assert(readFileSync(sandbox.configPath, "utf8").includes("max_tokens = 900"), "another setting is saved beside the problem");
  },

  "a file that rhebok cannot read is said first, and nothing can be saved": async ({ page, sandbox }) => {
    sandbox.writeConfig();
    writeFileSync(sandbox.configPath, "sources = [\nthis is not toml\n");
    await reloadPage(page);
    await openSection(page, "Retrieval");
    const list = await textOf(page, "[data-testid=file-errors]");
    assert(list.includes("rhebok cannot read config.toml") && list.includes("Correct the file by hand"), list);
    await typeInto(page, "hook.max_tokens", "900");
    await checked(page);
    assert(await page.$eval(`${BAR} .base-button-main`, (el) => el.disabled), "Save is off");
    await openSection(page, "Advanced");
    assert(!(await page.$(RAW)), "there is no text to change");
    await waitForText(page, "you cannot change it here");
    await assertPlain(page, "a file that rhebok cannot read");
  },

  "a source goes in and out of the list by keyboard, and a wrong one is explained": async ({ page, sandbox }) => {
    writeFileSync(sandbox.configPath, `sources = ["${sandbox.corpus}"]\nindex_transcripts = false\n`);
    await reloadPage(page);
    await openSection(page, "Sources");
    await typeInto(page, "sources", "notes/of/mine");
    await waitForText(page, "Use an absolute path, or one that starts with ~/.");
    await assertPlain(page, "a wrong path");
    await typeInto(page, "sources", sandbox.corpus);
    await waitForText(page, "This is in the list already.");
    await typeInto(page, "sources", sandbox.root);
    await page.waitForFunction(() => [...document.querySelectorAll("button")].some((b) => b.innerText === "Add folder" && !b.disabled), { timeout: 10_000 });
    await page.keyboard.press("Enter");
    await page.waitForSelector(`[data-item="${sandbox.root}"]`);
    await waitForFocus(page, "input[name=sources]", "after a source is added");
    await pressKeyOn(page, "Remove", `//*[@data-item='${sandbox.root}']`);
    await gone(page, `[data-item="${sandbox.root}"]`);
    await waitForFocus(page, `[data-item="${sandbox.corpus}"] button`, "after a source is removed");
    await page.keyboard.press("Enter");
    await gone(page, `[data-item="${sandbox.corpus}"]`);
    await waitForFocus(page, "[data-path=sources]", "after the last source is removed");
    await assertPlain(page, "no source");
  },

  "a source that is not there any more is marked": async ({ page, sandbox }) => {
    const lost = join(sandbox.root, "lost");
    writeFileSync(sandbox.configPath, `sources = ["${sandbox.corpus}", "${lost}"]\nindex_transcripts = false\n`);
    await reloadPage(page);
    await openSection(page, "Sources");
    assert((await textOf(page, `[data-item="${lost}"]`)).includes("Missing"), await textOf(page, `[data-item="${lost}"]`));
    assert(!(await textOf(page, `[data-item="${sandbox.corpus}"]`)).includes("Missing"), "the other source is there");
    await assertPlain(page, "a source that is missing");
  },

  "only the source that is not there is marked, also beside one with a longer name and with a slash at its end": async ({ page, sandbox }) => {
    const [notes, old, lost] = ["notes", "notes-old", "lost"].map((name) => join(sandbox.home, name));
    mkdirSync(notes, { recursive: true });
    writeFileSync(sandbox.configPath, `sources = ["${notes}", "~/notes", "${old}", "${lost}/"]\nindex_transcripts = false\n`);
    await reloadPage(page);
    await openSection(page, "Sources");
    const missing = await page.$$eval("[data-path=sources] [data-item]", (all) => all.filter((el) => el.innerText.includes("Missing")).map((el) => el.dataset.item));
    assert(missing.join() === [old, `${lost}/`].join(), `marked as missing: ${missing}`);
    await typeInto(page, "sources", `${sandbox.home}/other/`);
    await page.waitForSelector("[data-testid=sources-candidate-error]");
    await typeInto(page, "sources", "~/other/");
    await page.waitForSelector("[data-testid=sources-candidate-error]");
    await typeInto(page, "sources", `${notes}/`);
    await page.waitForFunction(() => [...document.querySelectorAll("button")].some((b) => b.innerText === "Add folder" && !b.disabled), { timeout: 10_000 });
  },

  "an entry that is in the file twice goes out one at a time": async ({ page, sandbox }) => {
    const lost = join(sandbox.root, "lost");
    const write = (sources) => writeFileSync(sandbox.configPath, `sources = ${JSON.stringify(sources)}\nindex_transcripts = false\n`);
    const rows = () => page.$$eval("[data-path=sources] [data-item]", (all) => all.map((el) => el.dataset.item));
    write([sandbox.corpus, sandbox.corpus, sandbox.root]);
    await reloadPage(page);
    await openSection(page, "Sources");
    await pressKeyOn(page, "Remove", `//*[@data-item='${sandbox.corpus}']`);
    await page.waitForSelector(BAR);
    assert((await rows()).join() === [sandbox.corpus, sandbox.root].join(), `the list: ${await rows()}`);
    await waitForFocus(page, `[data-item="${sandbox.corpus}"] button`, "after the first of two is removed");
    await checked(page);
    assert((await textOf(page, "#field-sources-verdict")) === `${sandbox.corpus} is removed once, and is still in the list.`, await textOf(page, "#field-sources-verdict"));
    await clickButton(page, "Save", "data-testid='save-bar'");
    const preview = await textOf(page, "[data-testid=diff-preview]");
    assert(preview.includes(`New: ${sandbox.corpus}, ${sandbox.root}`), preview);
    await pressKeyOn(page, "Discard");
    write([lost, lost, `${lost}-too`]);
    await reloadPage(page);
    await openSection(page, "Sources");
    assert((await page.$$("[data-testid=file-errors] li")).length === 3, "three problems in the file");
    write([`${lost}-too`]);
    await openTab(page, "Memories");
    await openTab(page, "Settings");
    await page.waitForFunction(() => document.querySelector("[data-testid=file-errors]").innerText.includes("1 problem in"));
    assert((await page.$$("[data-testid=file-errors] li")).length === 1, await textOf(page, "[data-testid=file-errors]"));
    assert((await page.$$("[data-path=sources] .settings-error")).length === 1, "the field says it once too");
  },

  "what rhebok skips is a list too": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Sources");
    await typeInto(page, "ignore", "*.tmp");
    await page.keyboard.press("Enter");
    await page.waitForSelector("[data-item='*.tmp']");
    await saveSettings(page);
    assert(/ignore = \[[^\]]*"\*\.tmp"/.test(readFileSync(sandbox.configPath, "utf8")), readFileSync(sandbox.configPath, "utf8"));
  },

  "each quality shows what the last bench measured": async ({ page, sandbox }) => {
    const bench = ["instant", "fast", "balanced", "thorough", "exhaustive"].map((tier, i) => ({ tier, recall_at_5: 0.7 + i / 20, p50_ms: 10 * (i + 1), p95_ms: 90 }));
    await openWith(page, sandbox, "Retrieval", { answers: { "/api/stats": changed((stats) => ({ ...stats, bench })) } });
    await waitForText(page, "finds 75 of 100, 20 ms");
    const row = await page.$eval("input[name='hook.quality'][value='4']", (el) => el.closest("label").innerText.replace(/\s+/g, " "));
    assert(row === "exhaustive looks at 80 passages, and follows links two steps far finds 90 of 100, 50 ms", row);
    await assertPlain(page, "qualities with measurements");
  },

  "the weights are a table with a name for every field": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Advanced");
    const heads = await page.$$eval(".settings-weights thead th", (all) => all.map((el) => el.innerText.replace(/\s+/g, " ")));
    assert(heads.join("|") === "Kind|Default|Every search weights|Prompt hook hook.weights|Searches by your agent mcp.weights", heads.join("|"));
    assert((await fieldText(page, "hook.weights.transcript")).includes("As every search"), await fieldText(page, "hook.weights.transcript"));
    assert((await fieldText(page, "mcp.weights.transcript")).includes("A default of its own"), await fieldText(page, "mcp.weights.transcript"));
    await page.waitForSelector("input[aria-label='Sessions, prompt hook'], input[aria-label='Sessions, Prompt hook']");
    await typeInto(page, "hook.weights.pdf", "-4");
    await page.waitForSelector("[data-path='hook.weights.pdf'] .settings-error");
    assert((await fieldText(page, "hook.weights.pdf")).includes("Changed"), await fieldText(page, "hook.weights.pdf"));
    await assertPlain(page, "a wrong weight");
    await typeInto(page, "hook.weights.pdf", "0.5");
    await saveSettings(page);
    assert(/\[hook\.weights\]\s*pdf = 0\.5/.test(readFileSync(sandbox.configPath, "utf8")), readFileSync(sandbox.configPath, "utf8"));
    const field = await page.$("input[name='hook.weights.pdf']");
    await field.click({ count: 3 });
    await page.keyboard.press("Backspace");
    await saveSettings(page);
    assert(!readFileSync(sandbox.configPath, "utf8").includes("pdf = 0.5"), "an empty field takes the weight away");
  },

  "the text of the file tells what is wrong in it, and can be undone": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Advanced");
    const before = await valueOf(page, RAW);
    await page.type(RAW, "= nonsense");
    await pressKeyOn(page, "Apply to form");
    await waitForText(page, "This is not correct TOML");
    await assertPlain(page, "text that is not TOML");
    await pressKeyOn(page, "Undo");
    assert((await valueOf(page, RAW)) === before, "the text of the file is back");
    await waitForFocus(page, ".settings-group", "after Undo");
    await page.waitForSelector("button::-p-aria(Copy the text of config.toml)");
  },

  "backups go to the places that are chosen": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Updates & backup");
    await clickLabel(page, "backup.targets", "Google Drive");
    await clickLabel(page, "backup.targets", "Amazon S3");
    await typeInto(page, "backup.s3.bucket", "my-bucket");
    await typeInto(page, "backup.s3.region", "eu-west-1");
    await typeInto(page, "backup.drive.folder_id", "my-folder");
    await typeInto(page, "backup.drive.client_secret_file", "/home/drive.json");
    await checked(page);
    await pressKeyOn(page, "Save", "//*[@data-testid='save-bar']");
    await page.waitForSelector("[data-testid=diff-preview]");
    const rows = await page.$$eval("[data-testid=diff-preview] li", (all) => all.map((el) => el.innerText.replace(/\s+/g, " ")));
    const says = (name, value) => rows.some((row) => row.startsWith(name) && row.endsWith(`New: ${value}`));
    assert(rows.length === 5 && says("Where backups go", "drive, s3") && says("Bucket, Amazon S3", "my-bucket") && says("Region, Amazon S3", "eu-west-1") && says("Folder id, Google Drive", "my-folder") && says("Client secret file, Google Drive", "/home/drive.json"), rows.join("\n"));
    await assertPlain(page, "backups to two places");
    await pressKeyOn(page, "Write config.toml");
    await gone(page, BAR);
    const file = readFileSync(sandbox.configPath, "utf8");
    assert(/targets = \["drive", "s3"\]/.test(file) && file.includes('bucket = "my-bucket"') && file.includes('client_secret_file = "/home/drive.json"'), file);
  },

  "Documents and Memory save what a person switches": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Memory");
    await press(page, "input[role=switch][name='memory.enabled']");
    await openSection(page, "Documents");
    await page.select("select[name='pdf.ocr']", "off");
    await waitForText(page, "2 unsaved changes");
    await saveSettings(page);
    const file = readFileSync(sandbox.configPath, "utf8");
    assert(/\[memory\]\s*enabled = false/.test(file) && /\[pdf\]\s*ocr = "off"/.test(file), file);
  },
};
