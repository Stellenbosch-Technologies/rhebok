# rhebok for Claude Code

rhebok gives Claude Code your own knowledge base: your notes, papers, saved web
pages and past Claude Code and Codex sessions, indexed and searched on your
own machine. Before each prompt it adds the most relevant passages, but only
when they clear a confidence gate, and Claude can search the knowledge base
itself through rhebok's MCP tools.

## You also need the rhebok program

This plugin connects rhebok to Claude Code. The indexing and searching are done
by the `rhebok` program, which you install separately:

```bash
curl -fsSL https://github.com/Stellenbosch-Technologies/rhebok/releases/latest/download/install.sh | sh
```

The [install guide](https://github.com/Stellenbosch-Technologies/rhebok/blob/main/docs/install.md)
lists what you need first (a Mac with Apple silicon or Linux on x86_64 or
arm64, and [Ollama](https://ollama.com)) and other ways to install. Until the program is
installed, the plugin says so at the start of each session and otherwise does
nothing.

## What the plugin adds

- The `rhebok-prehook` mod, which adds relevant passages from your knowledge
  base to each prompt. It asks rhebok's MCP server through the `rhebok_get_context`
  tool, falls back to running `rhebok` itself when the server does not answer,
  and shows what it found on the status line. It also runs `rhebok` once when a
  session starts, so the prompt hook knows the mod is injecting.
- A prompt hook that injects instead when the mod is not running, or when you
  choose it. `/rhebok-prehook mod`, `/rhebok-prehook command` or
  `/rhebok-prehook off` picks which one injects, in every session.
- A session-start hook that shows your rhebok memories and refreshes the index
  in the background.
- MCP tools to get the context for a message, search the knowledge base,
  follow its links, re-index it, and save and forget memories.
- Slash commands, among them `/rhebok-search`, `/rhebok-status` and `/rhebok-index`.

## Try it

After `rhebok install` has indexed a folder of your notes, ask Claude Code:

1. **Find a decision you wrote down.** "What did we decide about the database
   for the billing service, and why?" Claude answers from your notes and names
   the file. `/rhebok-search billing database decision` shows the matching
   passages themselves.
2. **Reuse an earlier fix.** "How did we fix the flaky login test last time?"
   Claude searches your past sessions and summarizes what worked.
3. **Save a rule for later sessions.** "Remember: always run the linter before
   you commit." Claude saves it as a lesson, and later sessions in that project
   start with it. `/rhebok-memories` lists what is saved.

If a question finds nothing, run `/rhebok-status` to see what is indexed.

## Where your data goes

By default rhebok embeds your files with a local model through Ollama and
keeps its index on your disk. That index includes your past Claude Code and
Codex sessions, unless you set `index_transcripts = false`. The passages rhebok
adds to a prompt go to your model provider with that prompt.

rhebok has no telemetry. It goes online only to check for a newer release, to
fetch an embedding or OCR model it needs, and to fetch pages you add with
`rhebok add <url>`. If you turn them on, it also sends text to an embedding
endpoint you choose (every note it indexes, and the text of each prompt it
searches for), sends scanned pages to an OCR service you choose, and backs up to
your own S3 bucket or Google Drive.

Retrieved text is added to your prompts as reference data, marked so that it
cannot pass as your own words. The
[security model](https://github.com/Stellenbosch-Technologies/rhebok/blob/main/docs/security-model.md)
says what can reach your prompts and how to limit it.
The [privacy policy](https://github.com/Stellenbosch-Technologies/rhebok/blob/main/docs/privacy.md)
says what is stored, what leaves your machine, and how to delete it.

## Help

The [troubleshooting guide](https://github.com/Stellenbosch-Technologies/rhebok/blob/main/docs/troubleshooting.md)
covers the common problems. Report a bug in an
[issue](https://github.com/Stellenbosch-Technologies/rhebok/issues), ask a
question in [Discussions](https://github.com/Stellenbosch-Technologies/rhebok/discussions),
and report a security problem
[privately](https://github.com/Stellenbosch-Technologies/rhebok/security/advisories/new).

rhebok is free software under the
[GNU AGPL v3.0](https://github.com/Stellenbosch-Technologies/rhebok/blob/main/LICENSE).
