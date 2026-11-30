import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { assert, openTab } from "../helpers.mjs";

export const fresh = true;

const QUERY = "kestrelwick";
const FILLER_NOTES = 260;

async function indexLargeCorpus(sandbox) {
  const dir = join(sandbox.corpus, "filler");
  mkdirSync(dir, { recursive: true });
  for (let i = 0; i < FILLER_NOTES; i++) {
    writeFileSync(join(dir, `note-${i}.md`), `# Filler note ${i}\n\nPlain filler paragraph number ${i} about scheduling, rotas and ordinary office tasks.\n`);
  }
  writeFileSync(join(sandbox.corpus, "kestrelwick.md"), "# Kestrelwick cluster\n\nThe kestrelwick cluster hosts the nightly rotas and the shared scheduling tasks.\n");
  sandbox.indexed = true;
  sandbox.writeConfig();
  await sandbox.run("index");
}

async function search(page) {
  await openTab(page, "Search");
  const input = await page.waitForSelector('input[placeholder^="Search your knowledge base"]');
  await input.click({ count: 3 });
  await input.type(QUERY);
  await page.keyboard.press("Enter");
}

export const tests = {
  "a search with the boost on names the rare word and the hit it lifted": async ({ page, sandbox, snap }) => {
    await indexLargeCorpus(sandbox);
    sandbox.writeConfig("\n[hook.weights]\nrare_word = 0.5\n");
    try {
      await page.reload({ waitUntil: "networkidle0" });
      await search(page);
      await page.waitForSelector("[data-testid=rare-terms]", { timeout: 15_000 });
      const terms = await page.$eval("[data-testid=rare-terms]", (el) => el.innerText);
      assert(/kestrelwick/i.test(terms), `the rare word is listed: ${terms}`);
      await page.waitForSelector("[data-testid=boost-note]", { timeout: 15_000 });
      const cards = await page.$$eval("[data-testid=boost-note]", (notes) =>
        notes.map((n) => ({
          note: n.innerText,
          card: n.parentElement.innerText,
          shown: [...n.parentElement.querySelectorAll("span.font-mono")].map((e) => e.innerText.trim()).find((t) => /^\d\.\d{3}$/.test(t)),
        })));
      assert(cards.length > 0, "a boosted hit carries a note");
      for (const c of cards) {
        assert(/kestrelwick/i.test(c.card), `the note sits on the kestrelwick card: ${c.card}`);
        assert(/before source weighting/i.test(c.note), `the note says what the numbers are: ${c.note}`);
        const [, unboosted, boosted] = (c.note.match(/raw (\d\.\d{3}) → (\d\.\d{3})/) ?? []).map(Number);
        const shown = Number(c.shown);
        assert(Number.isFinite(unboosted) && Number.isFinite(boosted) && Number.isFinite(shown), `the note and the card carry numbers: ${c.note} / ${c.shown}`);
        assert(boosted > unboosted, `the boost lifted the raw ${unboosted} to ${boosted}`);
        assert(shown > unboosted, `the shown relevance ${shown} is above the raw ${unboosted}`);
        assert(/\d+%/.test(c.note), `the note carries the share of rare-word weight: ${c.note}`);
      }
      await snap("boosted");
    } finally {
      sandbox.writeConfig();
    }
  },

  "a search with the boost off shows no rare-word panel": async ({ page, sandbox, snap }) => {
    sandbox.writeConfig();
    await page.reload({ waitUntil: "networkidle0" });
    await search(page);
    await page.waitForSelector("[data-testid=fused-column]", { timeout: 15_000 });
    assert((await page.$("[data-testid=rare-terms]")) === null, "no rare-word panel while the boost is off");
    assert((await page.$("[data-testid=boost-note]")) === null, "no boost note while the boost is off");
    await snap("unboosted");
  },
};
