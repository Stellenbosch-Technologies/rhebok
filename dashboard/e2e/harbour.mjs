import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { openTab, reloadPage } from "./helpers.mjs";

export const HARBOUR = "harbour log pilot boat met the grain ship at the north quay";
export const TIDES = "read the tide tables on paper before you leave the harbour";
export const PONTOON = "the pontoon in the inner basin was painted white in spring";
export const CRANE = "the crane on the north quay needs new grease every month";
export const BREAKWATER = "The breakwater keeps the swell out of the harbour.";
export const FIELD = "Search your knowledge base";
export const LONG_TITLE = "The pontoon in the inner basin and the white paint that it was given in the first week of spring";

const LOG_DAYS = 14;

export async function indexHarbour(sandbox) {
  const note = (name, text) => writeFileSync(join(sandbox.corpus, `${name}.md`), text);
  for (let day = 1; day <= LOG_DAYS; day++) {
    note(`harbour-log-${day}`, `# Harbour log ${day}\n\nThe pilot boat met the grain ship at the north quay at ${day} o'clock.\n`);
  }
  note("tide-tables", "---\nsuperseded-by: \"Tide app\"\n---\n# Tide tables\n\nRead the tide tables on paper before you leave the harbour.\n");
  note("tide-app", "# Tide app\n\nRead the tide times in the app before you leave the harbour.\n");
  note("tide-board", "---\nstatus: superseded\n---\n# Tide board\n\nRead the tide board on the quay before you leave the harbour.\n");
  note("breakwater", `# Breakwater\n\n${BREAKWATER}\n\n## Repairs\n\n${`${BREAKWATER} `.repeat(28)}\n`);
  note("pontoon", `# ${LONG_TITLE}\n\nThe pontoon in the inner basin was painted white in spring.\n`);
  sandbox.indexed = true;
  sandbox.writeConfig();
  await sandbox.run("index");
  await sandbox.run("memory", "add", "--kind", "fact", "--title", "The crane", CRANE);
}

export const agent = (id, promptHook, state = "connected") => ({
  id, name: id, gives: "", homepage: "", recommended: false, snippet: null, instructions: false,
  detected: { installed: true, version: null, config_path: null },
  status: { state },
  capabilities: { mcp: true, prompt_hook: promptHook, session_hook: false, transcripts: false, instructions: false },
});

export const json = (body, status = 200) => ({ status, contentType: "application/json", body: JSON.stringify(body) });

const answersFor = new WeakMap();

export async function answerInstead(page, answers) {
  if (answersFor.has(page)) return Object.assign(answersFor.get(page), answers);
  answersFor.set(page, { ...answers });
  await page.setRequestInterception(true);
  page.on("request", async (request) => {
    const { pathname } = new URL(request.url());
    const answer = answersFor.get(page)[pathname];
    if (!answer) return request.continue();
    const real = async () => (await fetch(request.url())).json();
    return request.respond({ ...json(null), ...(await answer(real, request)) });
  });
}

export const withAgents = (agents) => async () => json({ agents: agents(), snippets: { mcp_json: "", codex_toml: "" } });

export const changed = (change) => async (real) => json(change(await real()));

export async function connect(page, ...agents) {
  await answerInstead(page, { "/api/agents": withAgents(() => agents) });
  await reloadPage(page);
  const known = page.waitForResponse((response) => response.url().endsWith("/api/agents"));
  await openTab(page, "Search");
  await known;
}

export async function openSection(page, section) {
  await openTab(page, "Settings");
  await page.waitForSelector("[data-testid=settings]");
  await page.waitForFunction((name) => {
    const item = [...document.querySelectorAll("[data-testid=settings] nav button")].find((b) => b.innerText.trim().startsWith(name));
    item?.click();
    return document.querySelector("[data-testid=settings] h2")?.innerText === name;
  }, { timeout: 10_000 }, section);
}

export async function typeInto(page, key, value) {
  const field = await page.waitForSelector(`input[name="${key}"]`);
  await field.click({ count: 3 });
  await page.keyboard.press("Backspace");
  await field.type(value);
}

export async function saveSettings(page) {
  await page.waitForFunction(() => {
    const bar = document.querySelector("[data-testid=save-bar]");
    return bar && !bar.innerText.includes("Checking");
  }, { timeout: 10_000 });
  await page.evaluate(() => [...document.querySelectorAll("[data-testid=save-bar] button")].find((b) => b.innerText.startsWith("Save")).click());
  await page.waitForSelector("[data-testid=diff-preview]", { timeout: 10_000 });
  await page.evaluate(() => [...document.querySelectorAll("[data-testid=save-bar] button")].find((b) => b.innerText.startsWith("Write config.toml")).click());
  await page.waitForFunction(() => !document.querySelector("[data-testid=save-bar]"), { timeout: 10_000 });
}

export const summary = (page) => page.$eval("[data-testid=search-summary]", (el) => el.innerText.replace(/\n+/g, "\n"));
export const headline = (page) => page.$eval("[data-testid=search-summary] h1", (el) => el.innerText);
export const sentRows = (page) => page.$$eval(".hits [data-hit], .hit-rows:not(.not-sent *) [data-hit]", (all) => all.map((el) => el.innerText));
export const focused = (page) => page.evaluate(() => document.activeElement.getAttribute("aria-label") ?? document.activeElement.innerText ?? document.activeElement.tagName);

export async function waitForSummary(page, words, timeout = 10_000) {
  await page
    .waitForFunction((w) => document.querySelector("[data-testid=search-summary]")?.innerText.includes(w), { timeout }, words)
    .catch(async () => {
      throw new Error(`“${words}” does not come; the page says:\n${await summary(page).catch(() => "nothing")}`);
    });
}
