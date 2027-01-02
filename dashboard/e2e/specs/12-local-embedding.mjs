import { readFileSync, writeFileSync } from "node:fs";
import { assert, openTab, reloadPage, waitForText } from "../helpers.mjs";

export const fresh = true;

export const env = { ORT_DYLIB_PATH: "/nonexistent" };

const GEMMA = "embeddinggemma-2:270m-bf16-text";

function writeConfig(sandbox, embed) {
  writeFileSync(
    sandbox.configPath,
    `sources = ["${sandbox.corpus}"]\nindex_transcripts = false\n\n[embed]\nollama_url = "${sandbox.ollama.url}"\n${embed}`,
  );
}

const gemma = `model = "${GEMMA}"\ndimensions = 512\n`;

async function api(page, path) {
  return page.evaluate(async (path) => (await fetch(path)).json(), path);
}

async function openEmbedding(page) {
  await openTab(page, "Settings");
  await page.waitForSelector("[data-testid=settings]");
  const button = await page.waitForSelector("xpath/.//*[@data-testid='settings']//nav//button[normalize-space()='Embedding']");
  await button.click();
  await page.waitForFunction(() => document.querySelector("[data-testid=settings] h2")?.innerText === "Embedding");
}

async function pickThisComputer(page) {
  const radio = await page.waitForSelector(
    "xpath/.//*[@data-testid='embed-runs-in']//label[normalize-space()='rhebok itself, without Ollama' and not(ancestor::fieldset[@disabled])]",
  );
  await radio.click();
}

async function runtimeInstall(page) {
  return (await api(page, "/api/embed/local")).runtime_install;
}

export const tests = {
  "the choice is offered only for the Gemma model": async ({ page, sandbox }) => {
    writeConfig(sandbox, "");
    await reloadPage(page);
    await openEmbedding(page);
    await page.waitForSelector("[data-testid=embed-choice]");
    await page.waitForNetworkIdle({ idleTime: 300 });
    assert(!(await page.$("[data-testid=embed-runs-in]")), "a Qwen3 config has no choice of the program");

    writeConfig(sandbox, gemma);
    await reloadPage(page);
    await openEmbedding(page);
    await page.waitForSelector("[data-testid=embed-runs-in] fieldset");
    const text = await page.$eval("[data-testid=embed-runs-in]", (el) => el.innerText);
    assert(text.startsWith("Program\nOllama\nrhebok itself, without Ollama"), text);
  },

  "picking this computer without ONNX Runtime offers Set up and the install line and writes nothing": async ({ page, sandbox, snap }) => {
    writeConfig(sandbox, gemma);
    await reloadPage(page);
    await openEmbedding(page);
    await pickThisComputer(page);
    await page.waitForSelector("[data-testid=local-setup]");
    await waitForText(page, await runtimeInstall(page));
    await page.waitForSelector("xpath/.//*[@data-testid='local-setup']//button[normalize-space()='Set up' and not(@disabled)]");
    assert(!(await page.$("[data-testid=save-bar]")), "a choice that cannot run yet leaves nothing unsaved");
    await snap("this-computer-needs-setup");
    const config = await api(page, "/api/config");
    assert(config.effective.embed.backend === "ollama", `backend on disk: ${config.effective.embed.backend}`);
  },

  "a failed set up says so and switches nothing": async ({ page, sandbox, snap }) => {
    writeConfig(sandbox, gemma);
    const before = readFileSync(sandbox.configPath, "utf8");
    await reloadPage(page);
    await openEmbedding(page);
    await pickThisComputer(page);
    const setUp = await page.waitForSelector("xpath/.//*[@data-testid='local-setup']//button[normalize-space()='Set up' and not(@disabled)]");
    await setUp.click();
    await page.waitForSelector("[data-testid=local-setup-note]", { timeout: 60_000 });
    const note = await page.$eval("[data-testid=local-setup-note]", (el) => el.innerText);
    assert(note.includes("did not finish") && note.includes("Embedding still runs in Ollama"), note);
    assert(note.includes(await runtimeInstall(page)), `the note must say why set up failed: ${note}`);
    await snap("this-computer-setup-failed");
    assert(readFileSync(sandbox.configPath, "utf8") === before, "a failed set up leaves config.toml alone");
    const local = await api(page, "/api/embed/local");
    assert(local.setup.ok === false && local.setup.running === false, JSON.stringify(local.setup));
  },

  "health shows the embed process when embedding runs on this computer": async ({ page, sandbox, snap }) => {
    writeConfig(sandbox, "");
    await reloadPage(page);
    await openTab(page, "Health");
    await page.waitForSelector("[data-testid=embed-line]");
    assert(!(await page.$("[data-testid=embed-process]")), "an Ollama backend has no embed process row");

    writeConfig(sandbox, `backend = "local"\n${gemma}`);
    await reloadPage(page);
    await openTab(page, "Health");
    await page.waitForSelector("[data-testid=embed-process]");
    await page.waitForFunction(() => /The last test (took|failed)/.test(document.querySelector("[data-testid=embed-line]").innerText), { timeout: 20_000 });
    const row = await page.$eval("[data-testid=embed-process]", (el) => el.innerText);
    assert(row.includes("Embed process"), row);
    assert(!row.includes("starts with the next prompt"), `a process that cannot start must not say it starts: ${row}`);
    assert(row.includes(await runtimeInstall(page)), row);
    const line = await page.$eval("[data-testid=embed-line]", (el) => el.innerText);
    assert(line.includes("on this computer") && !line.includes(sandbox.ollama.url), line);
    await snap("health-embed-process");
  },
};
