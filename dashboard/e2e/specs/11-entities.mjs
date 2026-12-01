import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { assert, openTab } from "../helpers.mjs";

export const fresh = true;

const FILLER_NOTES = 60;
const ENTITY_CONFIG = "\n[entities]\nenabled = true\nlink = true\nmatch = true\n\n[hook.weights]\nrare_word = 0.5\n";

async function indexEntityCorpus(sandbox) {
  const dir = join(sandbox.corpus, "filler");
  mkdirSync(dir, { recursive: true });
  for (let i = 0; i < FILLER_NOTES; i++) {
    writeFileSync(join(dir, `note-${i}.md`), `# filler ${i}\n\nplain lowercase paragraph number ${i} about rotas, scheduling and ordinary office tasks.\n`);
  }
  writeFileSync(join(sandbox.corpus, "review.md"), "# pooling review\n\nGraham Kendall reviewed the pooling design and asked for a second pass.\n");
  writeFileSync(join(sandbox.corpus, "rollout.md"), "# rollout sign-off\n\nGraham Kendall signed off the rollout after the second pass.\n");
  writeFileSync(join(sandbox.corpus, "visit.md"), "# site visit\n\nZelda Moorcroft visited the site once and wrote nothing else down.\n");
  sandbox.indexed = true;
  sandbox.writeConfig(ENTITY_CONFIG);
  await sandbox.run("index");
}

async function graphPayload(page, query = "") {
  return page.evaluate(async (q) => (await fetch(`/api/graph${q}`)).json(), query);
}

async function controlsText(page) {
  await page.waitForSelector("[data-testid=entity-controls]", { timeout: 15_000 });
  return page.$eval("[data-testid=entity-controls]", (el) => el.innerText);
}

export const tests = {
  "the graph names only entities that connect documents, and a filter widens it": async ({ page, sandbox, snap }) => {
    await indexEntityCorpus(sandbox);
    try {
      await page.reload({ waitUntil: "networkidle0" });
      const names = (g) => g.entities.map((e) => e.name);
      const linked = await graphPayload(page);
      assert(names(linked).includes("Graham Kendall"), `the shared name is in the graph: ${names(linked)}`);
      assert(!names(linked).includes("Zelda Moorcroft"), `the lone name is not: ${names(linked)}`);
      const graham = linked.entities.find((e) => e.name === "Graham Kendall");
      assert(graham.kind && graham.docs >= 2, `the entity carries its kind and document count: ${JSON.stringify(graham)}`);
      assert(linked.entities_total === linked.entities.length, `a small graph is not capped: ${linked.entities_total} vs ${linked.entities.length}`);
      const all = await graphPayload(page, "?min_docs=1");
      assert(names(all).includes("Zelda Moorcroft"), `min_docs=1 returns the lone name: ${names(all)}`);

      await openTab(page, "Graph");
      let text = await controlsText(page);
      assert(text.includes(`Hide entities (${linked.entities.length})`), `the control counts the linked entities: ${text}`);
      await page.select("[data-testid=min-docs]", "1");
      await page.waitForFunction((n) => document.querySelector("[data-testid=entity-controls]").innerText.includes(`(${n})`), { timeout: 15_000 }, all.entities.length);
      await snap("graph-min-docs-1");
      await page.select("[data-testid=min-docs]", "2");
      await page.waitForFunction((n) => document.querySelector("[data-testid=entity-controls]").innerText.includes(`(${n})`), { timeout: 15_000 }, linked.entities.length);
    } finally {
      sandbox.writeConfig();
    }
  },

  "hide entities removes them from the graph": async ({ page, sandbox, snap }) => {
    sandbox.writeConfig(ENTITY_CONFIG);
    try {
      await page.reload({ waitUntil: "networkidle0" });
      await openTab(page, "Graph");
      const before = await controlsText(page);
      assert(/Hide entities \(\d+\)/.test(before), `entities are shown by default: ${before}`);
      await snap("graph-with-entities");
      await page.click("[data-testid=toggle-entities]");
      const after = await controlsText(page);
      assert(/Show entities \(\d+\)/.test(after), `the control now offers to show them: ${after}`);
      assert((await page.$("[data-testid=min-docs]")) === null, "the minimum-documents filter hides with the entities");
      await snap("graph-entities-hidden");
    } finally {
      sandbox.writeConfig();
    }
  },

  "a search that names an entity lists it on the Search tab": async ({ page, sandbox, snap }) => {
    sandbox.writeConfig(ENTITY_CONFIG);
    try {
      await page.reload({ waitUntil: "networkidle0" });
      await openTab(page, "Search");
      const input = await page.waitForSelector('input[placeholder^="Search your knowledge base"]');
      await input.click({ count: 3 });
      await input.type("what did Graham Kendall review");
      await page.keyboard.press("Enter");
      await page.waitForSelector("[data-testid=matched-entities]", { timeout: 20_000 });
      const text = await page.$eval("[data-testid=matched-entities]", (el) => el.innerText);
      assert(/Graham Kendall/.test(text), `the matched name is listed: ${text}`);
      assert(!/Zelda/.test(text), `a name the question did not use is not: ${text}`);
      await snap("search-names-matched");
    } finally {
      sandbox.writeConfig();
    }
  },
};
