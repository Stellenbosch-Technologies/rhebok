import { clickButton, openTab, reloadPage, waitForText } from "./helpers.mjs";
import { answerInstead, json } from "./harbour.mjs";

export { json };

const ALL = ["mcp", "prompt_hook", "session_hook", "transcripts", "instructions"];
export const SNIPPETS = { mcp_json: `{ "mcpServers": { "rhebok": { "command": "/a/long/path/${"folder/".repeat(20)}rhebok" } } }`, codex_toml: "[mcp_servers.rhebok]" };
export const UNREADABLE = "/home/.gemini/settings.json cannot be read as JSON: expected `,` at line 3";


export const agent = (id, name, state, gets, more = {}) => ({
  id, name, gives: "", homepage: `https://${id}.example`, recommended: false, snippet: null,
  detected: { installed: true, version: "1.2.3", config_path: `/home/.${id}/config.toml` },
  status: { state },
  capabilities: Object.fromEntries(ALL.map((capability) => [capability, gets.includes(capability)])),
  ...more,
});

export const claude = agent("claude-code", "Claude Code", "connected", ["mcp", "prompt_hook", "session_hook", "transcripts"], { recommended: true });
export const codex = agent("codex", "OpenAI Codex CLI", "not_connected", ["mcp", "prompt_hook", "transcripts", "instructions"], { instructions: false });
export const gemini = agent("gemini", "Gemini CLI", "broken", ["mcp", "prompt_hook"], { status: { state: "broken", reason: UNREADABLE } });
export const hermes = agent("hermes", "Hermes Agent", "stale", ["mcp", "prompt_hook", "session_hook"], { status: { state: "stale", reason: "the plugin is out of date; run `rhebok connect hermes`" } });
export const cursor = agent("cursor", "Cursor", "not_connected", ["mcp"], { detected: { installed: false, version: null, config_path: null } });
export const desktop = agent("claude-desktop", "Claude Desktop", "not_connected", ["mcp", "prompt_hook", "session_hook"], { detected: { installed: false, version: null, config_path: null } });
export const EVERY = [claude, codex, gemini, hermes, cursor, desktop];

export const agents = (list) => async () => json({ agents: list, snippets: SNIPPETS });
export const now = (agent, state, more = {}) => ({ ...agent, status: { state }, ...more });
export const text = (page, selector) => page.$eval(selector, (el) => el.innerText.replace(/\s*\n\s*/g, "\n"));
export const card = (page, id) => text(page, `[data-agent=${id}]`);
export const button = (id, name) => `[data-agent=${id}] button[aria-label^="${name} "]`;

export async function openWith(page, list, answers = {}) {
  await answerInstead(page, { "/api/agents": agents(list), ...answers });
  await page.evaluate(() => window.localStorage.setItem("rhebok.setup.dismissed", "1"));
  await reloadPage(page);
  await openTab(page, "Integrations");
  await page.waitForSelector("[data-testid=integrations]");
}

export async function press(page, selector) {
  await page.focus(selector);
  await page.keyboard.press("Enter");
}

export async function openSetup(page, answers = {}) {
  await answerInstead(page, { "/api/agents": agents(EVERY), ...answers });
  await page.evaluate(() => window.localStorage.clear());
  await reloadPage(page);
  await page.waitForSelector("[data-testid=onboarding]");
}

export const typeFolder = (page, folder) => page.type("input[aria-label='folder to index']", folder);
export const goToAgents = async (page) => {
  await clickButton(page, "Continue without saving");
  await waitForText(page, "An agent that you connect");
};
