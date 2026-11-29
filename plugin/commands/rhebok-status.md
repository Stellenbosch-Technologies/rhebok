---
description: Show knowledge base size, model, and retrieval settings
allowed-tools: Bash(rhebok:*)
---

Run `rhebok status --json` and summarize it. Call out anything that looks
wrong: zero `documents`, a stored `model` that differs from `configured_model`,
`vectors_pending` above zero, a non-null `store_unavailable`, any
`install_checks` entry with `ok: false`, any `config_problems`, a `hook_binary`
whose `state` is not `same`, or no `sources`.
