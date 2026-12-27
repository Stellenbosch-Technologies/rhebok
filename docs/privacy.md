---
headline: "rhebok privacy policy: what it reads, stores and sends"
description: "What rhebok reads and stores on your machine, what leaves it and when, how long data is kept, and how to delete it. rhebok has no telemetry and no accounts."
---

# Privacy policy

Last updated: 23 December 2026.

This policy covers the `rhebok` program and its plugins for Claude Code and
other agents. rhebok is free software published by Stellenbosch Technologies.

rhebok runs on your machine. Stellenbosch Technologies runs no server for it,
and does not receive your files, prompts, searches or memories. rhebok has no
accounts, no telemetry and no analytics.

## What rhebok reads

- The files and folders you list in `sources`, and each URL or file you pass
  to `rhebok add`.
- Your past Claude Code and Codex sessions on this machine. This is on by
  default. To stop it, set `index_transcripts = false`.
- The text of each prompt, while the prompt hook is on, so that it can search
  for matching passages. rhebok does not save the prompt as part of the
  search. A prompt is indexed only as part of a session, as above.

## What rhebok stores

rhebok keeps these on your disk:

- an index of the text it read, with the embeddings made from it;
- memories: lessons, facts and episodes that you or your agent saved, and
  short summaries that a model writes from finished sessions;
- a record of which documents it retrieved and when, and a log;
- its settings, and any token you give it.

`rhebok status` shows where the index and the settings are.

## What leaves your machine

**Your agent's model provider.** rhebok adds passages to your prompts, and
returns passages when the agent searches. Your agent sends them to its model
provider with the rest of the conversation, under that provider's own privacy
policy. For Claude Code, that provider is Anthropic unless you chose another.

**Requests that rhebok makes by default.** None of them carries your files or
prompts:

- a daily request to GitHub for the newest release, and the download when you
  update. To stop the check, set `check = false` under `[update]`;
- a download of an embedding model or an OCR model, when you choose one that
  rhebok fetches from Hugging Face or ModelScope.

**Requests that happen only when you ask or turn them on:**

| What you do | What is sent | Where |
|---|---|---|
| Run `rhebok add <url>` | A request for that page | The site you named |
| Set a remote embedding endpoint | The text of what rhebok indexes, and of each prompt it searches for | The endpoint you chose |
| Set `ollama_url` to another machine | The same text, and the text of sessions and files that a chat model summarizes | That machine |
| Set `ocr_engine = "http"` | Images of scanned pages | The `ocr_url` you chose |
| Turn on backups | Your index, memories and settings. File contents are encrypted unless you turn encryption off | Your own S3 bucket or Google Drive |

[Backups](backups.md#encryption) says what a storage provider can still see
when encryption is on. Each service handles what it receives under its own
privacy policy.

## How long data is kept, and how to delete it

- **Indexed files.** When you delete a file, the next `rhebok index` removes it
  from the index.
- **A folder you take out of `sources`, and anything you added with
  `rhebok add`.** Their text stays in the index until you run
  `rhebok index --reindex`, which rebuilds the index from your current
  `sources` only.
- **Sessions.** They stay in the index until the agent deletes the session
  file. `index_transcripts_max_age_days` sets a shorter limit. After you set
  `index_transcripts = false`, the next `rhebok index` removes them.
- **Memories.** They stay until you delete them with
  `rhebok memory forget <id>` or in the dashboard. Past `max_memories`, rhebok
  removes the oldest episodes. Turning session indexing off does not delete
  episodes that were already written.
- **Everything.** `rhebok uninstall --purge` deletes the index, the memories,
  the settings, the logs and the stored tokens. Backups stay in your own
  storage until you delete them there.

## Children

rhebok is a tool for software developers. It is not made for people under 18.

## Changes and questions

A change to this policy is a commit to this file, so its
[history](https://github.com/Stellenbosch-Technologies/rhebok/commits/main/docs/privacy.md)
shows every earlier version.

Ask a question in an
[issue](https://github.com/Stellenbosch-Technologies/rhebok/issues). For
anything you do not want to make public, use a
[private report](https://github.com/Stellenbosch-Technologies/rhebok/security/advisories/new).

The [security model](security-model.md) says what can reach your agent's prompt
and how rhebok marks it.
