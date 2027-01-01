export async function openTab(page, name) {
  const [tab] = await page.$$(`xpath/.//header//button[normalize-space()='${name}'] | .//nav//button[normalize-space()='${name}'] | .//button[normalize-space()='${name}']`);
  if (!tab) throw new Error(`no tab named ${name}`);
  await tab.click();
}

export async function waitForText(page, text, timeout = 10_000) {
  await page.waitForFunction((t) => document.body.innerText.includes(t), { timeout }, text);
}

export function assert(condition, message) {
  if (!condition) throw new Error(message);
}

export async function clickButton(page, text, within = "") {
  const scope = within ? `//*[@${within}]` : "";
  const handle = await page.waitForSelector(
    `xpath/${scope}//button[normalize-space()='${text}' and not(@disabled)]`,
    { timeout: 15_000 },
  );
  await handle.click();
}

export async function searchFor(page, question) {
  await openTab(page, "Search");
  const input = await page.waitForSelector('input[placeholder^="Search your knowledge base"]');
  await input.click({ count: 3 });
  await input.type(question);
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => document.querySelector("form[role=search] button").innerText === "Search", { timeout: 15_000 });
  await page.waitForSelector("[data-testid=search-summary]", { timeout: 15_000 });
}

export async function openStages(page) {
  await clickButton(page, "See the five stages");
  await page.waitForSelector("[data-testid=fused-column]", { timeout: 5_000 });
}

export async function reloadPage(page) {
  await page.reload({ waitUntil: "networkidle0" });
}
