import { type ChatMessage, type PromptPreprocessorController } from "@lmstudio/sdk";
import { spawn } from "node:child_process";

// The install command replaces this with the absolute path of the rhebok binary.
const RHEBOK_BIN = "__RHEBOK_BIN_PATH__";
const UNINSTALLED: string = "__RHEBOK_BIN__";
const TIMEOUT_MS = Number(process.env.RHEBOK_PLUGIN_TIMEOUT_MS || 4_000);

type ContextResponse = {
  block?: unknown;
};

function failOpen(): Promise<null> {
  return Promise.resolve(null);
}

function workingDirectory(ctl: PromptPreprocessorController): string | null {
  try {
    return ctl.getWorkingDirectory();
  } catch {
    return null;
  }
}

function contextArgs(cwd: string | null): string[] {
  return cwd === null ? ["context", "--json"] : ["context", "--json", "--cwd", cwd];
}

function runContext(text: string, cwd: string | null): Promise<ContextResponse | null> {
  if (RHEBOK_BIN === UNINSTALLED) return failOpen();

  return new Promise((resolve) => {
    let child;
    try {
      child = spawn(RHEBOK_BIN, contextArgs(cwd), {
        stdio: ["pipe", "pipe", "pipe"],
        windowsHide: true,
      });
    } catch {
      resolve(null);
      return;
    }

    let stdout = "";
    let settled = false;
    const finish = (value: ContextResponse | null) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve(value);
    };

    const timer = setTimeout(() => {
      try {
        child.kill("SIGKILL");
      } catch {
        // The child may already be gone.
      }
      finish(null);
    }, TIMEOUT_MS);

    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (chunk: string) => {
      stdout += chunk;
    });
    child.stderr.on("data", () => {
      // Deliberately not surfaced: never log prompts or context.
    });
    child.on("error", () => finish(null));
    child.on("close", (code) => {
      if (code !== 0 || !stdout.trim()) {
        finish(null);
        return;
      }
      try {
        const parsed = JSON.parse(stdout) as ContextResponse;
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

export async function preprocess(
  _ctl: PromptPreprocessorController,
  userMessage: ChatMessage,
): Promise<ChatMessage> {
  const text = userMessage.getText();
  if (text.trim().length === 0) return userMessage;
  if (text.trimStart().startsWith("/")) return userMessage;

  const response = await runContext(text, workingDirectory(_ctl));
  const block = response?.block;
  if (typeof block !== "string" || block.trim().length === 0) return userMessage;

  // replaceText keeps attachments and inserts the block at the beginning of
  // the user message; the original text remains after it.
  userMessage.replaceText(`${block}\n\n${text}`);
  return userMessage;
}

export async function main(context: {
  withPromptPreprocessor: (register: typeof preprocess) => unknown;
}) {
  context.withPromptPreprocessor(preprocess);
}