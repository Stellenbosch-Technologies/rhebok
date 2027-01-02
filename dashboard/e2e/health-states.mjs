import { assert, openTab, reloadPage } from "./helpers.mjs";
import { answerInstead, json } from "./harbour.mjs";

export { json };

const NOW = Math.floor(Date.now() / 1000);
export const DAY = 86400;
export const ROOT = "/Users/anna/Library/Application Support/rhebok";
export const INSTALL = `"/Users/anna/work/rhebok/target/debug/rhebok" install`;
const CONNECT = { kind: "connect", agent: "claude-code" };
const COMMAND = { kind: "command", command: INSTALL };
export const PROJECT = "/Users/anna/.claude/projects/-Users-anna-work-harbour";
export const TITLE = "main .tab:not([hidden]) h1";
const CHECKING = "Checking rhebok…";
export const WORDS = "main .tab:not([hidden]) .page-head [role=status]";
export const EMBED = "[data-testid=embed-line]";
export const VERSION = "[data-testid=version-card]";
export const INDEX = "[data-testid=index-panel]";
export const FINDS = "[data-testid=retrieval-panel]";
export const SKIPPED = "[data-testid=skipped-panel]";

export const passes = (name) => ({ name, ok: true, detail: `${ROOT}/${name}`, fix: null });
export const fails = (name, detail, fix) => ({ name, ok: false, detail, fix });

export const ALL_FINE = ["binary", "plugin", "marketplace", "registration", "path"].map(passes);
export const ALL_BROKEN = [
  fails("binary", `this binary is /Users/anna/work/rhebok/target/debug/rhebok, not ${ROOT}/bin/rhebok`, COMMAND),
  fails("plugin", `no plugin files at ${ROOT}/plugin`, CONNECT),
  fails("marketplace", "no marketplace `rhebok` pointing at the plugin directory", CONNECT),
  fails("registration", "rhebok@rhebok is not installed in Claude Code", CONNECT),
  fails("path", "`rhebok` is not on PATH", COMMAND),
];

export const OLLAMA = { backend: "ollama", url: "http://localhost:11434", model: "qwen3-embedding:0.6b" };
export const LOCAL = { backend: "local", url: null, model: "embeddinggemma-2" };
export const ANSWERS = { ok: true, latency_ms: 42, dimensions: 1024, ...OLLAMA };
export const REFUSES = { ...ANSWERS, ok: false, dimensions: null, error: "Ollama is not running at http://localhost:11434" };
export const PROCESS = {
  supported: true, reason: null, backend: "local", gemma: true, runtime: "/opt/lib/libonnxruntime.dylib", files: "ok", model_dir: "/m",
  server: { pid: 77, rss_bytes: 9, idle_secs: 60, served: 3 }, load_failure: null, socket_too_long: false,
  process: "process 77, 412 MB, idle 1 min", runtime_install: "brew install onnxruntime", setup: { running: false, ok: null, code: null, log: null, error: null },
};

export const install = (checks = ALL_FINE, { errors = [], embed = OLLAMA } = {}) => ({
  root: ROOT, binary: `${ROOT}/bin/rhebok`, exe: `${ROOT}/bin/rhebok`, checks, embed, config: { path: "/Users/anna/.config/rhebok/config.toml", errors },
});

export const version = (more = {}) => ({ pid: 1, installed: "0.4.0", latest: "0.4.0", url: null, checked_at: NOW - 7200, error: null, no_release: false, update_available: null, update: null, ...more });
export const NEWER = { latest: "0.5.0", update_available: "0.5.0", url: "https://example.org/0.5.0" };
export const updating = (more = {}) => ({ pid: 5, started_at: NOW, from: "0.4.0", to: "0.5.0", phase: "downloading", message: "rhebok-0.5.0.tar.gz", done: false, ok: null, ...more });

export const stats = (more = {}) => ({
  documents: 1284, chunks: 9120, by_source: { markdown: 712, transcript: 498, pdf: 61, web: 13 }, sessions_by_agent: { "claude-code": 401, codex: 97 },
  model: "qwen3-embedding:0.6b@1024+qwen3", skipped: [], skipped_ignored: 0, ocr_pending: [], bench: null, bench_at: null, bench_provenance: null,
  tiers: { hook: 1, mcp: 3 }, hook_threshold: 0.66, memory: { fact: 1, lesson: 14, episode: 41 }, ...more,
});

const BENCH = [["instant", 0.7, 21, 60], ["fast", 0.9, 38, 90], ["balanced", 0.9, 38, 150], ["thorough", 0.93, 120, 310], ["exhaustive", 0.93, 260, 1290]]
  .map(([tier, recall_at_5, p50_ms, p95_ms]) => ({ tier, recall_at_5, p50_ms, p95_ms }));
export const MEASURED = { bench: BENCH, bench_at: NOW - 3 * DAY, bench_provenance: { cases: 60, documents: 1284, chunks: 9120 } };

export const skip = (path, kind, detail, io) => ({ path, kind, detail, ...(io ? { io } : {}) });
export const LOCKED = skip("/Users/anna/notes/locked.md", "unreadable", "Permission denied (os error 13)", { kind: "PermissionDenied", os_error: 13 });
export const SKIPPED_FILES = [
  LOCKED,
  skip("/Users/anna/notes/papers/broken.pdf", "failed", "the PDF has no pages"),
  skip("/Users/anna/notes/papers/a-scan-of-the-map-of-the-harbour-with-a-very-long-name-that-nobody-shortened.pdf", "scanned", "no text layer"),
  skip("/Users/anna/notes/papers/blank.pdf", "ocr_empty", ""),
  skip(`${PROJECT}/now.jsonl`, "settling", "changed 20 seconds ago"),
  ...Array.from({ length: 60 }, (_, i) => skip(`${PROJECT}/session-${i}.jsonl`, "empty", "empty transcript")),
];

export const run = (more = {}) => ({ pct: 40.2, docs_done: 512, docs_total: 1284, chunks: 9, eta_s: 130, pid: 9, phase: "index", ...more });

export const text = (page, selector) => page.$eval(selector, (el) => el.innerText.replace(/\s+/g, " ").trim());
export const title = (page) => text(page, TITLE);
export const isOff = (page, name) => page.evaluate((n) => [...document.querySelectorAll("main .tab:not([hidden]) button")].find((b) => b.innerText.replace(/\s+/g, " ").trim() === n)?.getAttribute("aria-disabled") === "true", name);
export const has = async (page, selector, words) => {
  const all = await text(page, selector);
  assert(all.includes(words), `“${words}” is missing:\n${all}`);
};
export const lacks = async (page, selector, words) => {
  const all = await text(page, selector);
  assert(!all.includes(words), `“${words}” must not be here:\n${all}`);
};

export async function openHealth(page, answers = {}, isStillChecking = false) {
  const all = { "/api/install": install(), "/api/embed/test": ANSWERS, "/api/version": version(), "/api/stats": stats(), "/api/progress": { idle: true }, ...answers };
  await answerInstead(page, Object.fromEntries(Object.entries(all).map(([path, answer]) => [path, typeof answer === "function" ? answer : async () => json(answer)])));
  await reloadPage(page);
  await openTab(page, "Health");
  await page.waitForFunction((s, words, still) => (document.querySelector(s)?.innerText === words) === still, { timeout: 10_000 }, TITLE, CHECKING, isStillChecking);
}

export async function waitForTitle(page, words) {
  await page.waitForFunction((s, w) => document.querySelector(s)?.innerText === w, { timeout: 10_000 }, TITLE, words).catch(async () => {
    throw new Error(`the title is “${await title(page)}”, not “${words}”`);
  });
}

export async function pressKey(page, name) {
  await page.waitForFunction((n) => {
    const button = [...document.querySelectorAll("main .tab:not([hidden]) button")].find((b) => b.innerText.replace(/\s+/g, " ").trim() === n);
    button?.focus();
    return button && document.activeElement === button;
  }, { timeout: 10_000 }, name);
  await page.keyboard.press("Enter");
}

export async function waitForSetting(page, field) {
  await page.waitForSelector("[data-testid=settings]");
  await page.waitForFunction((id) => document.getElementById(id)?.checkVisibility(), { timeout: 10_000 }, field);
}
