var __defProp = Object.defineProperty;
var __getOwnPropDesc = Object.getOwnPropertyDescriptor;
var __getOwnPropNames = Object.getOwnPropertyNames;
var __hasOwnProp = Object.prototype.hasOwnProperty;
var __export = (target, all) => {
  for (var name in all)
    __defProp(target, name, { get: all[name], enumerable: true });
};
var __copyProps = (to, from, except, desc) => {
  if (from && typeof from === "object" || typeof from === "function") {
    for (let key of __getOwnPropNames(from))
      if (!__hasOwnProp.call(to, key) && key !== except)
        __defProp(to, key, { get: () => from[key], enumerable: !(desc = __getOwnPropDesc(from, key)) || desc.enumerable });
  }
  return to;
};
var __toCommonJS = (mod) => __copyProps(__defProp({}, "__esModule", { value: true }), mod);

// src/promptPreprocessor.ts
var promptPreprocessor_exports = {};
__export(promptPreprocessor_exports, {
  main: () => main,
  preprocess: () => preprocess
});
module.exports = __toCommonJS(promptPreprocessor_exports);
var import_node_child_process = require("node:child_process");
var RHEBOK_BIN = "__RHEBOK_BIN_PATH__";
var UNINSTALLED = "__RHEBOK_BIN__";
var TIMEOUT_MS = Number(process.env.RHEBOK_PLUGIN_TIMEOUT_MS || 4e3);
function failOpen() {
  return Promise.resolve(null);
}
function workingDirectory(ctl) {
  try {
    return ctl.getWorkingDirectory();
  } catch {
    return null;
  }
}
function contextArgs(cwd) {
  return cwd === null ? ["context", "--json"] : ["context", "--json", "--cwd", cwd];
}
function runContext(text, cwd) {
  if (RHEBOK_BIN === UNINSTALLED) return failOpen();
  return new Promise((resolve) => {
    let child;
    try {
      child = (0, import_node_child_process.spawn)(RHEBOK_BIN, contextArgs(cwd), {
        stdio: ["pipe", "pipe", "pipe"],
        windowsHide: true
      });
    } catch {
      resolve(null);
      return;
    }
    let stdout = "";
    let settled = false;
    const finish = (value) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve(value);
    };
    const timer = setTimeout(() => {
      try {
        child.kill("SIGKILL");
      } catch {
      }
      finish(null);
    }, TIMEOUT_MS);
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (chunk) => {
      stdout += chunk;
    });
    child.stderr.on("data", () => {
    });
    child.on("error", () => finish(null));
    child.on("close", (code) => {
      if (code !== 0 || !stdout.trim()) {
        finish(null);
        return;
      }
      try {
        const parsed = JSON.parse(stdout);
        finish(parsed && typeof parsed === "object" ? parsed : null);
      } catch {
        finish(null);
      }
    });
    child.stdin.on("error", () => finish(null));
    child.stdin.write(text);
    child.stdin.end();
  });
}
async function preprocess(_ctl, userMessage) {
  const text = userMessage.getText();
  if (text.trim().length === 0) return userMessage;
  if (text.trimStart().startsWith("/")) return userMessage;
  const response = await runContext(text, workingDirectory(_ctl));
  const block = response?.block;
  if (typeof block !== "string" || block.trim().length === 0) return userMessage;
  userMessage.replaceText(`${block}

${text}`);
  return userMessage;
}
async function main(context) {
  context.withPromptPreprocessor(preprocess);
}
// Annotate the CommonJS export names for ESM import in node:
0 && (module.exports = {
  main,
  preprocess
});
