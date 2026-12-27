# LM Studio plugin

rhebok can prepend a small block of the right context to the next prompt in
LM Studio. It is a prompt preprocessor, not a model tool: the model sees the
block before it generates, and the preprocessed message is saved in the chat
transcript.

## Install

```sh
rhebok plugin install lmstudio
```

Then restart LM Studio. The command writes this plugin to

```text
~/.lmstudio/extensions/plugins/rhebok/rhebok
```

(LM Studio's `plugins/<owner>/<name>` layout, matching the plugin's manifest)
and bakes in the absolute path of the installed `rhebok` binary, the one
`rhebok install` placed, so a Homebrew upgrade or a dev build does not leave
the plugin pointing at a path that no longer exists. Run `rhebok install`
first. An earlier build put the plugin under `plugins/lmstudio/rhebok`;
install and update remove that copy, or back it up if you edited it.
Restart LM Studio again after the install if the plugin was already loaded.

The plugin uses LM Studio's user-plugin loader. It does not need `npm install`
in the plugin folder: the compiled entry point and preprocessor are committed,
and `rhebok context` is a normal local process call.

## What it does

For every non-empty, non-slash-command user message it runs:

```sh
rhebok context --json --cwd <current working directory>
```

(without `--cwd` when the chat has no working directory) with the message on
stdin, a four-second timeout, and fail-open behavior. If
the binary is missing, exits non-zero, times out, prints invalid JSON, or
returns no block, the message is sent unchanged. A non-empty `block` is
prepended to the message text. Attachments are preserved because the plugin
uses `ChatMessage.replaceText`, which keeps file parts and inserts text at the
beginning.

The plugin makes no network calls, uses no credentials, and emits no telemetry.
It spawns the local rhebok binary and reads local files through it. It does not
log prompts or context.

## Update and remove

```sh
rhebok plugin status lmstudio
rhebok plugin update lmstudio
rhebok plugin uninstall lmstudio
```

- `status` prints `current`, `outdated`, `modified`, or `not installed`, and
  exits non-zero when the installed plugin is not the current build. An
  outdated plugin is unedited but was written by another rhebok version or for
  another binary; `update` replaces it without a backup. A modified plugin is
  one you edited (files LM Studio adds itself, `node_modules/` and
  `install-state.json`, do not count); `update` moves it to a backup under
  `~/.lmstudio/extensions/rhebok-plugin-backups/`, outside the plugins folder,
  and writes a fresh copy.
- `update` writes the current binary into the plugin and restarts the plugin
  with LM Studio. If the plugin was current, it says so.
- `uninstall` removes a current or outdated plugin. If you edited the plugin, it leaves
  the folder in place and says so rather than deleting your edits.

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
cd integrations/lmstudio
npm install
npm run build
npm test
```

`npm run build` writes `.lmstudio/production.js` (the SDK entry with the
preprocessor registered) and `test/preprocessor.bundle.js` (the plain
preprocessor used by `npm test`). Use `npm run build -- --bin /path/to/rhebok`
only when producing a standalone copy; `rhebok plugin install` writes the
binary path itself. The committed production file uses
`__RHEBOK_BIN_PATH__` and fails open until installed.