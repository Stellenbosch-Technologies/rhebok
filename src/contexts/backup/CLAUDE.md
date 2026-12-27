# Backup

**Backups carry the memory store, and a manifest is authenticated when a key
is configured.** Memories are the one store that cannot be rebuilt from
sources. `src/contexts/backup/infrastructure/snapshot.rs` archives `memory/db` and `memory/pack`
together under `contexts::memory::acquire_lock`; a backup that cannot take the lock
fails rather than write a generation without them. Restore writes only
`config.toml` and `golden.toml` from the config section, never another name a
manifest lists (such as `env`). It restores the memory store when it is
missing locally, replaces an existing one only with `--memories`, renames
the replaced store to `db.before-restore-<time>` instead of deleting it, and
skips memories embedded with another model or width. `--force` never touches
memories. With a backup key, each manifest carries an HMAC-SHA256 `auth` tag
over its canonical JSON minus the tag, under a key derived with its own
label. A tag that does not verify is refused with no override. With a key
configured, an encrypted manifest with no tag, which every earlier version
wrote, needs `--allow-unauthenticated-manifest`, and a manifest that says it
is unencrypted needs `--allow-unencrypted-manifest`. Without a key, neither
check runs. Keep those two flags separate: the
second trusts every byte the bucket's owner chooses, memories included. A
manifest stored under a generation key that its own `created_at` does not
derive is refused, and every restore prints the date and host of what it
restores, because `manifest/latest.json` is not authenticated.
`MANIFEST_VERSION` is 2, so an older binary refuses these backups instead of
silently skipping the memories. Do not change the labels in
`src/contexts/backup/infrastructure/crypto.rs`: the key id and the manifest tag of every existing
backup derive from them. `rhebok backup schedule` writes the installed
launcher (or Homebrew's opt link) single-quoted for `/bin/sh`, with `%`
escaped for cron, and refuses a path with a line break or a schedule that is
not five cron fields or an `@` macro. `tests/it/backup_restore.rs` and
`tests/it/backup_cli.rs` pin these. Builds before 0.2.0 wrote the same
`# rhebok-backup` line unquoted, which `/bin/sh` cannot run when the path has
a space. Every `rhebok install` (and so every `rhebok update`) therefore runs
`installation::migrate::quote_unquoted_cron`, which regenerates such a line through
`cron_line` in place, keeping its schedule, program and `RHEBOK_CONFIG`,
leaves a line already in the quoted form byte-identical, and warns about one
it cannot parse. An unquoted `RHEBOK_CONFIG=<config> <program>` is split at
the one ` /` whose tail is an absolute path ending in `rhebok`; more than one
such split is a warning, not a guess. It keeps the old program rather than
switching to `paths.bin` so that an install under a throwaway `HOME` never
points the user's real crontab at a sandbox binary.
