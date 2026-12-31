import { assert, clickButton, reloadPage, waitForText } from "../helpers.mjs";
import { answerInstead, changed, openSection, typeInto } from "../harbour.mjs";
import { assertPlain } from "../measure.mjs";
import { always, BAR, checked, fieldText, GEMMA, gone, json, localEmbed, onRead, openWith, press, pressKeyOn, textOf, waitForFocus, withEmbed } from "../settings-page.mjs";

const REBUILT = "[data-testid=settings-rebuilt][role=status]";

export const fresh = true;
export const allowErrors = [/status of 409/, /status of 422/, /status of 500/, /status of 503/];

export const tests = {
  "the test of the connection tells what came back": async ({ page, sandbox }) => {
    const result = (more) => always({ ok: true, latency_ms: 12, dimensions: 512, backend: "ollama", url: null, model: "stub", ...more });
    const run = async (answer) => {
      await answerInstead(page, { "/api/embed/test": answer });
      await pressKeyOn(page, "Test connection");
    };
    await openWith(page, sandbox, "Embedding");
    await run(result({}));
    await waitForText(page, "It gives 512 dimensions, with the model stub.");
    await assertPlain(page, "a connection that works");
    await run(result({ dimensions: 768 }));
    await waitForText(page, "The index expects 512 dimensions, so this model needs a full re-index.");
    await run(result({ ok: false, dimensions: null, error: "connection refused", url: "http://localhost:11434" }));
    await waitForText(page, "rhebok asked http://localhost:11434, and got this: connection refused");
    await assertPlain(page, "a connection that does not work");
    await run(always({ error: "the process ended" }, 500));
    await waitForText(page, "The test did not run");
    await waitForText(page, "the process ended");
    await waitForFocus(page, ".settings-test button", "after a test");
    await typeInto(page, "embed.batch", "8");
    await waitForText(page, "Save first to test your changes.");
  },

  "another model warns of a full re-index, and after the save it can start here": async ({ page, sandbox }) => {
    let started = null;
    await openWith(page, sandbox, "Embedding", {
      answers: {
        "/api/index": async (real, request) => {
          if (request.method() === "GET") return json({ run: started && { pid: 7, reindex: true, finished: true, ok: true, code: 0, log: "/logs/db.log" } });
          started = JSON.parse(request.postData());
          return json({ pid: 7, reindex: true }, 202);
        },
      },
    });
    await page.select("select[name='embed.choice']", "gemma");
    await page.waitForSelector("[data-testid=reindex-warning]");
    await checked(page);
    await assertPlain(page, "another model that is not saved");
    await clickButton(page, "Save", "data-testid='save-bar'");
    await waitForText(page, "After this the index needs a full re-index.");
    await pressKeyOn(page, "Write config.toml");
    await waitForText(page, "Saved. Now the index must be built again");
    await page.waitForFunction(() => document.activeElement?.innerText?.startsWith("Saved. Now the index"), { timeout: 10_000 });
    await assertPlain(page, "a saved model that needs a full re-index");
    await pressKeyOn(page, "Start full re-index");
    await waitForText(page, "The index is built again");
    assert((await page.$eval(REBUILT, (el) => el.innerText)).startsWith("The index is built again. Searches work again"), "a screen reader hears the end");
    assert((await page.$$("[data-testid=settings-notice] .base-notice")).length === 0, "the end is said once");
    assert(started.reindex === true, `the index run: ${JSON.stringify(started)}`);
    await page.click("[data-testid=settings-notice] .notice-close");
    await gone(page, "[data-testid=settings-notice]");
    await waitForFocus(page, "[data-testid=settings] h2", "after the message is closed");
  },

  "a model that rhebok does not know is named": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Embedding", { config: "model = \"my-own-model\"\n" });
    assert((await textOf(page, "[data-testid=embed-choice]")).includes("rhebok has no values of its own for this model."), await textOf(page, "[data-testid=embed-choice]"));
    assert((await page.$eval("select[name='embed.choice'] option:checked", (el) => el.innerText)) === "Another one: my-own-model", "the choice names the model");
  },

  "a remote endpoint is set, its token replaced and removed, and left again": async ({ page, sandbox }) => {
    try {
      await openWith(page, sandbox, "Embedding");
      await press(page, "input[name='embed.place'][value=remote]");
      await waitForText(page, "rhebok does not use an endpoint yet.");
      await typeInto(page, "endpoint.url", "not a url");
      await pressKeyOn(page, "Save endpoint");
      await page.waitForSelector("[data-path='endpoint.url'] .settings-error");
      await waitForFocus(page, ".settings-section button", "after a refusal");
      await assertPlain(page, "an endpoint that rhebok refuses");
      await typeInto(page, "endpoint.url", `${sandbox.ollama.url}/v1`);
      await typeInto(page, "endpoint.model", "stub-model");
      await pressKeyOn(page, "Set token");
      await waitForFocus(page, "input[name='embed.token']", "in the new token");
      await pressKeyOn(page, "Cancel");
      await waitForFocus(page, "[data-path='embed.token'] button", "after Cancel");
      await pressKeyOn(page, "Set token");
      await typeInto(page, "embed.token", "sk-e2e-never-shown");
      assert((await page.$eval("input[name='embed.token']", (el) => el.type)) === "password", "nobody can read the new token over your shoulder");
      await pressKeyOn(page, "Save endpoint");
      await waitForText(page, "The endpoint is saved in the env file");
      assert((await textOf(page, "[data-testid=token-state]")) === "Saved", "the token is saved");
      await assertPlain(page, "a remote endpoint in use");
      const isSaid = (words) => page.$$eval(".settings-section [role=status]", (all, w) => all.some((el) => el.innerText.includes(w)), words);
      const saveOnce = async () => {
        await pressKeyOn(page, "Save endpoint");
        await waitForText(page, "The endpoint is saved in the env file");
      };
      await page.type("input[name='endpoint.url']", "/more");
      assert(!(await isSaid("The endpoint is saved")), "another address is not saved yet");
      await typeInto(page, "endpoint.url", `${sandbox.ollama.url}/v1`);
      await saveOnce();
      await pressKeyOn(page, "Replace the token");
      assert(await isSaid("The endpoint is saved"), "nothing is changed yet");
      await page.type("input[name='embed.token']", "x");
      assert(!(await isSaid("The endpoint is saved")), "another token is not saved yet");
      await pressKeyOn(page, "Cancel");
      await saveOnce();
      await typeInto(page, "endpoint.model", "another-model");
      assert(!(await isSaid("The endpoint is saved")), "another model is not saved yet");
      await waitForText(page, "run a full re-index after you save");
      assert(!(await fieldText(page, "embed.token")).includes("Remove the token"), "a token that the endpoint needs cannot be removed");
      await press(page, "input[name='embed.place'][value=ollama]");
      await waitForText(page, "The model and the token stay there.");
      await assertPlain(page, "the way back from an endpoint");
      await pressKeyOn(page, "Use this computer");
      await page.waitForFunction(() => !document.body.innerText.includes("rhebok uses a remote endpoint now."));
      await waitForFocus(page, "input[name='embed.place'][value=ollama]", "after the way back");
      const config = await (await fetch(`${sandbox.url}/api/config`)).json();
      assert(config.endpoint.backend === "ollama", `the backend is ${config.endpoint.backend}`);
      await press(page, "input[name='embed.place'][value=remote]");
      await pressKeyOn(page, "Remove the token");
      await waitForText(page, "rhebok cannot show it to you again.");
      await assertPlain(page, "the question before a token is removed");
      await pressKeyOn(page, "Keep it");
      await waitForFocus(page, "[data-path='embed.token'] button", "after “Keep it”");
      await pressKeyOn(page, "Remove the token");
      await pressKeyOn(page, "Remove it");
      await page.waitForFunction(() => document.querySelector("[data-testid=token-state]")?.innerText === "Not set");
      await waitForFocus(page, "[data-path='embed.token']", "after the token is removed");
    } finally {
      await page.evaluate(() => fetch("/api/config/embed", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ url: null, model: null, token: null }) }));
    }
  },

  "what the environment sets is said and cannot be changed, and an error of the env file is said": async ({ page, sandbox }) => {
    const env_overrides = [["endpoint.url", "RHEBOK_EMBED_URL"], ["embed.token", "RHEBOK_EMBED_TOKEN"]].map(([setting, variable]) => ({ setting, variable }));
    const endpoint = { backend: "remote", url: "https://embed.example/v1", model: "m", error: "RHEBOK_EMBED_MODEL is not set" };
    await openWith(page, sandbox, "Embedding", { answers: { "/api/config": onRead((config) => ({ ...config, env_overrides, endpoint })) } });
    await waitForText(page, "The env file has a problem");
    await waitForText(page, "RHEBOK_EMBED_MODEL is not set");
    assert(await page.$eval("input[name='endpoint.url']", (el) => el.disabled), "the address cannot be changed");
    assert(!(await page.$eval("input[name='endpoint.model']", (el) => el.disabled)), "the model can be changed");
    assert((await fieldText(page, "embed.token")).includes("The environment sets this with RHEBOK_EMBED_TOKEN"), await fieldText(page, "embed.token"));
    assert(!(await page.$("[data-path='embed.token'] button")), "the token has no buttons");
    await assertPlain(page, "an endpoint from the environment");
    await press(page, "input[name='embed.place'][value=ollama]");
    const isOff = await page.$$eval("button", (all) => all.find((b) => b.innerText === "Use this computer").disabled);
    assert(isOff, "the way back is off while the environment sets the address");
  },

  "embedding on this computer is offered when it can run, and the reason is given when it cannot": async ({ page, sandbox }) => {
    await openWith(page, sandbox, "Embedding", { config: withEmbed(GEMMA), answers: { "/api/embed/local": always(localEmbed()) } });
    await press(page, "[data-testid=embed-runs-in] input[value=local]");
    await waitForText(page, "Save to change to it.");
    await checked(page);
    assert((await textOf(page, BAR)).includes("1 unsaved change"), await textOf(page, BAR));
    await assertPlain(page, "embedding on this computer, ready");
    await press(page, "[data-testid=embed-runs-in] input[value=ollama]");
    await gone(page, BAR);
    await answerInstead(page, { "/api/embed/local": always(localEmbed({ supported: false, reason: "this build has no local embedding" })) });
    await reloadPage(page);
    await openSection(page, "Embedding");
    await waitForText(page, "This computer cannot embed without Ollama: this build has no local embedding");
    assert(await page.$eval("[data-testid=embed-runs-in] fieldset", (el) => el.disabled), "the choice is off");
    await assertPlain(page, "embedding on this computer, not possible");
  },

  "the set up can be refused, runs in the background and ends with a message": async ({ page, sandbox }) => {
    let local = localEmbed({ files: "missing" });
    let start = () => json({ error: "another set up runs" }, 409);
    await openWith(page, sandbox, "Embedding", {
      config: withEmbed(GEMMA),
      answers: { "/api/embed/local": async (real, request) => (request.method() === "POST" ? start() : json(local)) },
    });
    await press(page, "[data-testid=embed-runs-in] input[value=local]");
    await assertPlain(page, "the set up of this computer");
    await pressKeyOn(page, "Set up");
    await waitForText(page, "another set up runs");
    await waitForText(page, "The set up did not start");
    start = () => {
      local = localEmbed({ files: "missing" }, { running: true });
      return json({ pid: 9 }, 202);
    };
    await pressKeyOn(page, "Set up");
    await waitForText(page, "You can follow it in /logs/db.log.");
    assert((await page.$eval("[data-testid=local-setup] button", (el) => el.innerText)) === "Setting up…", "the button says that it runs");
    await assertPlain(page, "a set up that runs", { widths: [390, 1400] });
    local = localEmbed({}, { ok: true, code: 0 });
    await waitForText(page, "The set up is done");
    await waitForFocus(page, "[data-testid=embed-runs-in]", "after the set up");
    await assertPlain(page, "a set up that is done");
  },

  "a set up runs on when rhebok does not say how it goes, and its end is said": async ({ page, sandbox }) => {
    let local = json(localEmbed({ files: "missing" }));
    let reads = 0;
    await openWith(page, sandbox, "Embedding", {
      config: withEmbed(GEMMA),
      answers: {
        "/api/embed/local": async (real, request) => {
          if (request.method() !== "POST") return (reads += 1, local);
          local = json({ error: "busy" }, 500);
          reads = 0;
          return json({ pid: 9 }, 202);
        },
      },
    });
    await press(page, "[data-testid=embed-runs-in] input[value=local]");
    await pressKeyOn(page, "Set up");
    await waitForText(page, "You can follow it in /logs/db.log.");
    for (let i = 0; reads < 2 && i < 60; i++) await new Promise((resolve) => setTimeout(resolve, 100));
    assert(reads >= 2, `the page asks again: ${reads}`);
    assert((await page.$eval("[data-testid=local-setup] button", (el) => el.innerText)) === "Setting up…", "the button says that it runs");
    local = json(localEmbed({}, { ok: true, code: 0 }));
    await waitForText(page, "The set up is done");
  },

  "when rhebok cannot say where embedding runs, the page says so and asks again": async ({ page, sandbox }) => {
    let local = json({ error: "busy" }, 500);
    await openWith(page, sandbox, "Embedding", { config: withEmbed(GEMMA), answers: { "/api/embed/local": async () => local } });
    const place = "[data-testid=embed-runs-in]";
    await waitForText(page, "rhebok gave no reason, only the number 500.");
    assert((await textOf(page, place)) === "Program rhebok gave no reason, only the number 500. Try again", await textOf(page, place));
    await assertPlain(page, "a program that is not known");
    await pressKeyOn(page, "Try again");
    await waitForFocus(page, `${place} button`, "after a second try that failed");
    local = json(localEmbed());
    await page.keyboard.press("Enter");
    await page.waitForSelector(`${place} input[value=local]`);
    await waitForFocus(page, place, "after a second try that worked");
  },

  "the program in the preview leads to its field, also before rhebok says where embedding runs": async ({ page, sandbox }) => {
    let release;
    let wait = null;
    await openWith(page, sandbox, "Embedding", { config: withEmbed(GEMMA), answers: { "/api/embed/local": async () => (await wait, json(localEmbed())) } });
    await press(page, "[data-testid=embed-runs-in] input[value=local]");
    await openSection(page, "Memory");
    await checked(page);
    await pressKeyOn(page, "Save", "//*[@data-testid='save-bar']");
    wait = new Promise((resolve) => (release = resolve));
    await pressKeyOn(page, "Program", "//*[@data-testid='diff-preview']");
    await page.waitForFunction(() => document.querySelector("[data-testid=settings] h2").innerText !== "Memory");
    assert((await textOf(page, "[data-testid=settings] h2")) === "Embedding", await textOf(page, "[data-testid=settings] h2"));
    await waitForFocus(page, "[data-testid=embed-runs-in]", "after the row of the preview");
    assert((await textOf(page, "[data-testid=embed-runs-in]")) === "Program Loading…", await textOf(page, "[data-testid=embed-runs-in]"));
    release();
    await page.waitForSelector("[data-testid=embed-runs-in] input[value=local]:checked");
    await waitForFocus(page, "[data-testid=embed-runs-in]", "after the answer");
  },

  "a set up that ends while another section is open is said on the way back": async ({ page, sandbox }) => {
    let local = localEmbed({ files: "missing" });
    let backend = "ollama";
    await openWith(page, sandbox, "Embedding", {
      config: withEmbed(GEMMA),
      answers: {
        "/api/config": onRead((c) => {
          c.effective.embed.backend = backend;
          c.file.embed.backend = backend;
          return c;
        }),
        "/api/embed/local": async (real, request) => {
          if (request.method() !== "POST") return json(local);
          local = localEmbed({ files: "missing" }, { running: true });
          return json({ pid: 9 }, 202);
        },
      },
    });
    await press(page, "[data-testid=embed-runs-in] input[value=local]");
    await pressKeyOn(page, "Set up");
    await waitForText(page, "You can follow it in");
    await openSection(page, "Memory");
    backend = "local";
    local = localEmbed({ backend }, { ok: true, code: 0 });
    await openSection(page, "Embedding");
    await waitForText(page, "The set up is done");
    await page.waitForFunction(() => document.querySelector("[data-testid=embed-runs-in] input:checked")?.value === "local", { timeout: 5_000 });
  },
};
