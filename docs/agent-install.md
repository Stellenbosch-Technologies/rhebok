---
headline: "Install rhebok with a coding agent"
description: "The steps a coding agent such as Claude Code or Codex follows to install rhebok for a person: check the machine and Ollama, ask, install, index and report."
---

# Install rhebok with a coding agent

This page is for a coding agent, such as Claude Code or Codex, that a person
asked to install rhebok. A person can read it too. The person pastes this
prompt:

```text
Install rhebok for me. Follow https://raw.githubusercontent.com/Stellenbosch-Technologies/rhebok/main/docs/agent-install.md
```

Agent: do these steps in order. Do not use `sudo` unless the person agrees.
Your shell cannot answer the installer's questions, so every command below is
unattended. Keep the person's answers short: ask once, then work.

## 1. Check the machine

rhebok runs on a Mac with Apple silicon, and on Linux (x86_64 or arm64) with
glibc 2.39 or newer, such as Ubuntu 24.04. On Windows it runs only inside WSL.
Run `uname -sm`, and on Linux `ldd --version | head -1`. If the machine is not
supported, tell the person why and stop. An Intel Mac is not supported.

## 2. Check Ollama

rhebok embeds notes with [Ollama](https://ollama.com) on this machine. Run:

```bash
curl -fsS http://localhost:11434/api/version
```

If it prints a version, go on. If not, Ollama is not installed or not running:

- **Mac:** tell the person to install the app from
  https://ollama.com/download and open it once. Wait until they say it runs.
- **Linux:** Ollama's installer needs `sudo`, `curl` and `zstd`. Ask the person
  whether you may run
  `curl -fsSL https://ollama.com/install.sh | sh`. If they say no, tell them
  to run it themselves, and wait.

Then run the `curl` command above again. Do not go on until it prints a
version.

## 3. Ask the person, in one message

Ask all of these together, and say that "defaults" is a fine answer:

1. Which folders should rhebok search (notes, papers, documents)? The default
   is to pick them later in the app.
2. Which embedding model: `qwen3` (the default, about 640 MB) or `gemma`
   (about 575 MB, needs Ollama 0.40 or newer)?
3. rhebok always connects Claude Code. Should it also connect Codex, Gemini
   CLI, Cursor, Claude Desktop and Hermes Agent, where they are installed?
   The default is yes.

If they want Claude Desktop connected and it is running, ask them to quit it
first. A running Claude Desktop writes its config back over rhebok's change.

## 4. Install

```bash
curl -fsSL https://github.com/Stellenbosch-Technologies/rhebok/releases/latest/download/install.sh | sh -s -- --yes --embed-model qwen3
```

Use `--embed-model gemma` if they chose Gemma. `--yes` downloads the
embedding model and connects every agent the installer finds. It never
downloads the optional session distillation model.

The installer puts `rhebok` in `~/.local/bin` (or `/usr/local/bin`). Your
shell may not see it yet, so call it by its full path for the rest of this
page, for example `~/.local/bin/rhebok`. If the output has an
`export PATH=...` line and no `path:` line, add that line to the person's
shell profile.

If they said no to an agent, run `rhebok disconnect <agent>` for it.

## 5. Point rhebok at the folders

If they named folders:

```bash
rhebok config set sources '["~/notes", "~/Documents/papers"]'
rhebok config check
rhebok index
```

The first index can take a few minutes. If they chose to pick folders later,
skip this step.

## 6. Check

Run `rhebok status`. Check these lines:

- `install:` ends in `ok`.
- `ollama:` says the embedding model is present.
- `documents:` is more than zero, if they named folders.

If a line shows a problem, run the install command again: it repairs what it
can and names the rest. Then read
[troubleshooting](https://github.com/Stellenbosch-Technologies/rhebok/blob/main/docs/troubleshooting.md).

## 7. Open the app and report

Start the app in the background, so your shell does not wait for it:

- Mac: `nohup rhebok app >/dev/null 2>&1 &`
- Linux: `nohup rhebok dashboard >/tmp/rhebok-dashboard.log 2>&1 &`, then
  give the person the URL that the log shows.

If they chose to pick folders later, tell them to follow the app's three-step
setup (folders, agents, first index).

Then tell the person, in a few lines, what you installed and connected. Tell
them to restart Claude Code and Claude Desktop so rhebok loads, and to run
`/hooks` once in Codex to trust rhebok's hook. To update later, they run
`rhebok update`, or click **Update** on the app's Health tab.
