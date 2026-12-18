import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const pluginRoot = path.resolve(here, "..");
const work = fs.mkdtempSync(path.join(os.tmpdir(), "rhebok-plugin-test-"));
const bin = path.join(work, "rhebok");
const production = path.join(work, "production.js");
const cwd = path.join(work, "cwd");
fs.mkdirSync(cwd);

fs.writeFileSync(
  bin,
  `#!/bin/sh
if [ "$FAKE_MODE" = "timeout" ]; then sleep 5; fi
if [ "$FAKE_MODE" = "fail" ]; then exit 3; fi
if [ "$FAKE_MODE" = "badjson" ]; then echo not-json; exit 0; fi
if [ "$FAKE_MODE" = "empty" ]; then echo '{"block":""}'; exit 0; fi
if [ "$FAKE_MODE" = "args" ]; then cat >/dev/null; printf '{"block":"ARGS: %s"}\\n' "$*"; exit 0; fi
printf '{"block":"CONTEXT for: %s"}\\n' "$(cat)"
`,
  { mode: 0o755 },
);

const source = fs.readFileSync(path.join(pluginRoot, "test/preprocessor.bundle.js"), "utf8");
const bundled = path.join(work, "preprocessor.bundle.js");
fs.writeFileSync(bundled, source.split('"__RHEBOK_BIN_PATH__"').join(JSON.stringify(bin)));

const imported = await import(pathToFileURL(bundled));
const plugin = imported.default ?? imported;
const preprocess = plugin.preprocess ?? plugin.default?.preprocess;
if (typeof preprocess !== "function") throw new Error("preprocessor bundle has no preprocess export");

function makeMessage(text, files = []) {
  const message = {
    text,
    files,
    replacedText: null,
    getText() {
      return this.text;
    },
    replaceText(next) {
      this.replacedText = next;
      this.text = next;
    },
  };
  return message;
}

const withCwd = { getWorkingDirectory: () => cwd };
const withoutCwd = {
  getWorkingDirectory: () => {
    throw new Error("This prediction process is not attached to a working directory.");
  },
};

async function run(text, mode, files = [], ctl = withCwd) {
  process.env.FAKE_MODE = mode;
  const message = makeMessage(text, files);
  await preprocess(ctl, message);
  return message;
}

const passesCwd = await run("hello world", "args");
assert.equal(passesCwd.replacedText, `ARGS: context --json --cwd ${cwd}\n\nhello world`);

const noWorkingDirectory = await run("hello world", "args", [], withoutCwd);
assert.equal(noWorkingDirectory.replacedText, "ARGS: context --json\n\nhello world");

const injected = await run("hello world", "block");
assert.equal(injected.replacedText, "CONTEXT for: hello world\n\nhello world");
assert.equal(injected.files.length, 0);

const withAttachment = await run("hello world", "block", [{ name: "note.txt" }]);
assert.deepEqual(withAttachment.files, [{ name: "note.txt" }]);
assert.equal(
  withAttachment.replacedText,
  "CONTEXT for: hello world\n\nhello world",
);

const empty = await run("hello world", "empty");
assert.equal(empty.replacedText, null);
assert.equal(empty.text, "hello world");

const slash = await run("/help", "block");
assert.equal(slash.replacedText, null);
assert.equal(slash.text, "/help");

const blank = await run("   \n", "block");
assert.equal(blank.replacedText, null);
assert.equal(blank.text, "   \n");

const failed = await run("hello world", "fail");
assert.equal(failed.replacedText, null);
assert.equal(failed.text, "hello world");

const bad = await run("hello world", "badjson");
assert.equal(bad.replacedText, null);
assert.equal(bad.text, "hello world");

process.env.RHEBOK_PLUGIN_TIMEOUT_MS = "100";
const timedOut = await run("hello world", "timeout");
assert.equal(timedOut.replacedText, null);
assert.equal(timedOut.text, "hello world");
delete process.env.RHEBOK_PLUGIN_TIMEOUT_MS;

fs.rmSync(work, { recursive: true, force: true });
console.log("plugin preprocessor tests passed");