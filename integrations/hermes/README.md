# rhebok for Hermes

rhebok gives Hermes your own knowledge base: notes, papers, saved web pages
and past agent sessions, indexed and searched on your own machine. Before each
model call the plugin adds the most relevant passages, but only when they clear
the confidence gate. Hermes also gets the same tools through the rhebok MCP
server when you configure it (`hermes mcp add rhebok -- rhebok mcp`).

## Install

Install the `rhebok` program separately first:

```bash
curl -fsSL https://github.com/Stellenbosch-Technologies/rhebok/releases/latest/download/install.sh -o /tmp/rhebok-install.sh
sh /tmp/rhebok-install.sh
```

Then install the plugin from the Hermes catalog:

```bash
hermes plugins install rhebok
hermes plugins enable rhebok
```

Or, while developing against a working copy, let rhebok install and register
the plugin for you:

```bash
rhebok connect hermes
```

Restart Hermes after either path. The plugin needs the `rhebok` binary on
`PATH` or in one of the usual install locations; without it the hooks
silently return no context and the status command says so.

## What it does

- `pre_llm_call` runs `rhebok context --json --prehook` on the user's message
  and returns the block as Hermes' injected context, exactly like the Claude
  Code hook. It skips slash commands and fails open (no context) when the
  binary is missing, errors, or times out after four seconds.
- `on_session_start` refreshes the index in the background.
- `/rhebok-status`, `/rhebok-search <query>` and `/rhebok-index` mirror the
  Claude Code commands.

The hook uses the process working directory because Hermes' `pre_llm_call`
payload does not carry one. In the CLI/TUI, start Hermes in the project. For
gateway or messaging sessions, use `/rhebok-search` or start the gateway in
the project root.

## Disclosures

- No network calls, no credentials, no telemetry.
- It runs the local `rhebok` binary and reads local files through it.
- At session start it spawns `rhebok index` as a background process.
- It does not update itself; updates come from Hermes or from `rhebok update`.
- Tested against Hermes 1.0.2.

## Development

```bash
hermes plugins validate integrations/hermes --install-deps
hermes plugins doctor integrations/hermes
python3 -m unittest discover -s integrations/hermes/tests -v
```

The catalog entry pins a commit of this directory. A catalog update is a new
commit plus a SHA-bump pull request to `NousResearch/hermes-agent`; the plugin
does not self-update.