# rhebok for LM Studio

This plugin prepends rhebok context to the next LM Studio prompt. It is a
prompt preprocessor, not a model tool: the model sees the block before it
generates, and the preprocessed message is saved in the chat transcript.

## Install

```sh
rhebok plugin install lmstudio
```

Then restart LM Studio. The command writes the plugin to
`~/.lmstudio/extensions/plugins/rhebok/rhebok` with the absolute path of the
installed `rhebok` binary baked in. `rhebok plugin update lmstudio` replaces an
outdated plugin, and moves a modified one to
`~/.lmstudio/extensions/rhebok-plugin-backups/` before it writes a fresh copy. `rhebok plugin uninstall lmstudio`
removes it; if you edited the plugin, the old folder is left in place with a
note rather than being deleted.

## What it does

For every non-empty, non-slash-command user message it runs:

```sh
rhebok context --json --cwd <current working directory>
```

(without `--cwd` when the chat has no working directory) with the message on
stdin, a 4-second timeout, and fail-open behavior. If the
command is missing, exits non-zero, times out, prints invalid JSON, or returns
no block, the message is sent unchanged. A non-empty `block` is prepended to
the message text. Attachments are preserved because the plugin uses
`ChatMessage.replaceText`, which keeps file parts and inserts text at the
beginning.

The plugin makes no network calls, uses no credentials, and emits no telemetry.
It spawns the local rhebok binary and reads local files through it. It does not
log prompts or context.

## Limits

- `rhebok context` does not index. Index the vault before relying on results;
  a missing index is a clear empty/no-match result, not a background build.
- The preprocessed block is saved in the chat transcript and remains visible
  after the plugin is removed. Do not use this for content you would not want
  persisted.
- This plugin targets LM Studio. Bionic's user-installed plugin loading was not
  verified, so no Bionic plugin is shipped by this folder.
- The plugin is not a substitute for `rhebok index` or for the MCP tools.

## Build

```sh
npm install
npm run build
```

`npm run build` writes `.lmstudio/production.js` (SDK entry with the
preprocessor registered) and `test/preprocessor.bundle.js` (the plain
preprocessor used by `npm test`). Use `npm run build -- --bin /path/to/rhebok`
only when producing a standalone copy; `rhebok plugin install` writes the
binary path itself. The committed production file uses the
`__RHEBOK_BIN_PATH__` placeholder and fails open until installed.