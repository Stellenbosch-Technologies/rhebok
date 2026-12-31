import { reloadPage } from "./helpers.mjs";
import { answerInstead, openSection, json } from "./harbour.mjs";

export { json };

export const SECTIONS = ["Sources", "Retrieval", "Embedding", "Memory", "Documents", "Updates & backup", "Advanced"];
export const GEMMA = "embeddinggemma-2:270m-bf16-text";
export const BAR = "[data-testid=save-bar]";
export const RAW = "textarea[aria-label='The text of config.toml']";

export const always = (body, status) => async () => json(body, status);
const passOn = async (request) => {
  const answer = await fetch(request.url(), { method: request.method(), headers: request.headers(), body: request.postData() });
  return json(await answer.json(), answer.status);
};
export const onSave = (answer) => async (real, request) => (request.method() === "POST" ? answer(request) : json(await real()));
export const onRead = (change) => async (real, request) => (request.method() === "POST" ? passOn(request) : json(change(await real())));

export const textOf = (page, selector) => page.$eval(selector, (el) => el.innerText.replace(/\s+/g, " ").trim());
export const fieldText = (page, path) => textOf(page, `[data-path="${path}"]`);
export const valueOf = (page, selector) => page.$eval(selector, (el) => el.value);
export const spoken = (page) => page.$eval(".settings > [role=status]", (el) => el.innerText);
export const gone = (page, selector) => page.waitForFunction((s) => !document.querySelector(s), { timeout: 10_000 }, selector);
export const press = async (page, selector) => (await page.waitForSelector(selector)).evaluate((el) => el.click());

export async function pressKeyOn(page, words, within = "") {
  const button = await page.waitForSelector(`xpath/${within}//button[starts-with(normalize-space(), "${words}") and not(@disabled)]`);
  await button.focus();
  await page.keyboard.press("Enter");
}

export async function waitForFocus(page, selector, why) {
  await page.waitForFunction((s) => document.activeElement?.matches(s), { timeout: 10_000 }, selector).catch(async () => {
    const has = await page.evaluate(() => document.activeElement.outerHTML.slice(0, 160));
    throw new Error(`${why}: the keyboard is on ${has}`);
  });
}

export async function openWith(page, sandbox, section, { config = "", answers } = {}) {
  sandbox.writeConfig(config);
  if (answers) await answerInstead(page, answers);
  await reloadPage(page);
  await openSection(page, section);
}

export const checked = (page) => page.waitForFunction((bar) => document.querySelector(bar) && !document.querySelector(bar).innerText.includes("Checking"), { timeout: 10_000 }, BAR);

export const withEmbed = (embed) => `model = "${embed}"\ndimensions = 512\n`;
export const localEmbed = (more, setup = {}) => ({
  supported: true, reason: null, backend: "ollama", gemma: true, runtime: "/opt/onnx/lib", files: "ok", model_dir: "/models", server: null,
  load_failure: null, socket_too_long: false, process: "", runtime_install: "brew install onnxruntime",
  setup: { running: false, ok: null, code: null, log: "/logs/db.log", error: null, ...setup }, ...more,
});


export async function clickLabel(page, path, words) {
  const label = await page.waitForSelector(`xpath///*[@data-path='${path}']//label[normalize-space()='${words}']`);
  await label.click();
}

export async function waitForValue(page, key, value) {
  const selector = `input[name="${key}"]`;
  await page.waitForFunction((s, v) => document.querySelector(s)?.value === v, { timeout: 5_000 }, selector, value).catch(async () => {
    throw new Error(`${key} is ${await valueOf(page, selector)}, not ${value}`);
  });
}
