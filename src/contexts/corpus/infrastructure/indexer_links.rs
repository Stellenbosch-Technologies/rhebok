use crate::contexts::corpus::infrastructure::discover::Unreadable;
use crate::contexts::corpus::infrastructure::indexer::Indexer;
use crate::contexts::corpus::loaders::links;
use crate::shared::domain::config::Config;
use crate::shared::domain::model::{Chunk, Document};
use anyhow::{bail, Result};

impl Indexer {
    pub fn prune_missing(&self, live_uris: &[String]) -> Result<usize> {
        self.prune_missing_keeping(live_uris, &Unreadable::default())
    }

    /// Like `prune_missing`, but a document under a folder that could not be
    /// listed this run is kept: discovery never reached it, so its absence
    /// from `live_uris` says nothing about whether it was deleted.
    pub fn prune_missing_keeping(
        &self,
        live_uris: &[String],
        unreadable: &Unreadable,
    ) -> Result<usize> {
        // Restrict to reachable documents BEFORE the empty-index guard, so an
        // index holding nothing but web clippings does not read as "populated"
        // and block a legitimate prune.
        let prunable: Vec<(String, String)> = self
            .store
            .all_doc_uris()?
            .into_iter()
            .filter(|(_, uri)| self.discoverable(uri))
            .collect();

        if live_uris.is_empty() && !prunable.is_empty() {
            bail!(
                "refusing to prune: discovery found no documents, but the index holds {}. \
                 Check `sources` in {}. To rebuild deliberately, run `rhebok index --reindex`.",
                prunable.len(),
                Config::config_path().display()
            );
        }

        if let Some(root) = self.emptied_source(&prunable, live_uris, unreadable) {
            bail!(
                "refusing to prune: source `{}` had documents and discovery found none under it. \
                 Check `sources` in {}. To rebuild deliberately, run `rhebok index --reindex`.",
                root.display(),
                Config::config_path().display()
            );
        }

        let live: std::collections::HashSet<&str> = live_uris.iter().map(|s| s.as_str()).collect();
        let mut removed = 0;
        for (id, uri) in prunable {
            if !live.contains(uri.as_str()) && !unreadable.keeps(&uri) {
                self.store.delete_document(&id)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// A configured source that held documents in the index and yields none
    /// this run. Its absence may be a folder that could not be read, which is
    /// handled by `unreadable`, so such a source is never reported here.
    fn emptied_source(
        &self,
        prunable: &[(String, String)],
        live_uris: &[String],
        unreadable: &Unreadable,
    ) -> Option<std::path::PathBuf> {
        self.config.sources.iter().find_map(|root| {
            let canonical = root.canonicalize().unwrap_or_else(|_| root.clone());
            let forms = [root.clone(), canonical.clone()];
            let blind = unreadable.dirs.iter().any(|dir| {
                forms
                    .iter()
                    .any(|form| dir.starts_with(form) || form.starts_with(dir))
            });
            let had = prunable
                .iter()
                .any(|(_, uri)| Self::uri_in_roots(uri, &forms));
            let now = live_uris
                .iter()
                .any(|uri| Self::uri_in_roots(uri, &forms));
            (had && !now && !blind).then(|| root.clone())
        })
    }

    fn uri_in_roots(uri: &str, roots: &[std::path::PathBuf]) -> bool {
        uri.strip_prefix("file://").is_some_and(|path| {
            let path = std::path::Path::new(path);
            roots.iter().any(|root| path.starts_with(root))
        })
    }

    /// Wikilinks are written by hand and resolve by title or filename stem, so this
    /// runs after all documents exist — a link may point forward to a note
    /// processed later in the same batch, or written in a previous run.
    /// Unresolvable targets are dropped silently: a link to a note you have not
    /// written yet is normal, not an error, and this must never log-spam.
    ///
    /// Also writes TYPED `LINKS_TO {kind}` edges for the lifecycle relations a
    /// document declares in frontmatter — `supersedes` and `superseded-by` —
    /// resolved through the same `by_key` map and the same fail-closed rule as a
    /// wikilink. These sit BESIDE the prose wikilink rather than replacing it:
    /// lbug MERGEs on the relationship property, so a pair carrying both has two
    /// edges. Unlike a wikilink, a relation that resolves to nothing is REPORTED
    /// on stderr — a wikilink to an unwritten note is normal, but a
    /// `superseded-by:` naming nothing is an authoring error worth surfacing.
    ///
    /// Also attaches `DERIVED_FROM` edges to a document's source domain and
    /// `MENTIONS` edges to a transcript's project entity. Both `domain` and
    /// `project` come from loader-populated `meta` and can be empty strings
    /// (no host on the URL, no `cwd` line in the transcript) — an empty value
    /// is guarded out so every domain-less/project-less document doesn't
    /// collapse onto one degenerate hub node that retrieval would then treat
    /// as connecting them all.
    pub fn resolve_links(&self, docs: &[Document]) -> Result<usize> {
        // Built from the STORE, not from `docs`. `rhebok add` calls this with a
        // single document; resolving against only that slice would make every
        // wikilink unresolvable, and re-adding an existing note would destroy the
        // edges it already had (upsert_document DETACH DELETEs its node first).
        //
        // Collect CANDIDATES first, then keep only unambiguous keys. Two notes
        // titled "README" — or two `README.md` files in different directories —
        // is the norm, not an edge case. Overwriting on collision would make
        // `[[README]]` resolve to whichever row the scan happened to yield last,
        // non-deterministically, and link the reader to the wrong project's note.
        // An ambiguous link must fail CLOSED, the same way an unresolvable one does.
        let mut candidates: std::collections::HashMap<String, std::collections::HashSet<String>> =
            Default::default();
        let mut by_uri: std::collections::HashMap<String, std::collections::HashSet<String>> =
            Default::default();
        for (id, title, uri) in self.store.all_doc_keys()? {
            by_uri
                .entry(links::normalize(&uri))
                .or_default()
                .insert(id.clone());
            if let Some(file_name) = uri.rsplit('/').next().map(str::trim) {
                if !file_name.is_empty() {
                    candidates
                        .entry(file_name.to_lowercase())
                        .or_default()
                        .insert(id.clone());
                }
            }
            let title = title.trim();
            if !title.is_empty() {
                candidates
                    .entry(title.to_lowercase())
                    .or_default()
                    .insert(id.clone());
            }
            if let Some(stem) = file_stem_of(&uri) {
                let stem = stem.trim();
                if !stem.is_empty() {
                    candidates
                        .entry(stem.to_lowercase())
                        .or_default()
                        .insert(id.clone());
                }
            }
        }
        // `id` as a THIRD key, subject to the same unambiguity rule as title and
        // stem: two records claiming `ADR-0004` resolve to neither. Sourced from
        // `docs` rather than `all_doc_keys`, which does not project `meta`.
        //
        // This widens what a `[[wikilink]]` can resolve to as well as what a
        // frontmatter relation can. That is intended — `[[ADR-0004]]` is a
        // reasonable thing to write — and measured to be inert on the current
        // vault, which contains zero links in that form.
        for d in docs {
            if let Some(fid) = d.meta.get("id").and_then(|v| v.as_str()) {
                let fid = fid.trim();
                if !fid.is_empty() {
                    candidates
                        .entry(fid.to_lowercase())
                        .or_default()
                        .insert(d.id.clone());
                }
            }
        }
        let by_key = only_unambiguous(candidates);
        let by_uri = only_unambiguous(by_uri);
        let wikilink_target = |target: &str| {
            let target = target.trim().to_lowercase();
            by_key.get(target.as_str()).or_else(|| {
                target
                    .rsplit('/')
                    .next()
                    .filter(|last| *last != target)
                    .and_then(|last| by_key.get(last))
            })
        };

        self.store.in_transaction(|store| {
            let mut n = 0;
            for d in docs {
                for target in &d.links {
                    if let Some(to) = wikilink_target(target) {
                        if to != &d.id {
                            store.link_documents(&d.id, to, "wikilink")?;
                            n += 1;
                        }
                    }
                }
                for target in &d.link_uris {
                    if let Some(to) = by_uri.get(&links::normalize(target)) {
                        if to != &d.id {
                            store.link_documents(&d.id, to, "link")?;
                            n += 1;
                        }
                    }
                }
                // Declared lifecycle relations become TYPED edges beside the prose
                // wikilink. The `kind` uses the vault's own hyphen spelling so an
                // edge in the dashboard reads the same as the frontmatter that
                // produced it.
                //
                // Resolved through the same `by_key` map and the same fail-closed
                // rule: a relation naming an id that is ambiguous, absent, or the
                // document itself writes no edge. A dangling `superseded-by:` is an
                // authoring error in the vault, and inventing an edge for it would
                // put a wrong answer in the graph.
                for (meta_key, kind) in [
                    ("supersedes", "supersedes"),
                    ("superseded_by", "superseded-by"),
                ] {
                    let Some(target) = d.meta.get(meta_key).and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let target = target.trim().to_lowercase();
                    if target.is_empty() {
                        continue;
                    }
                    match by_key.get(target.as_str()) {
                        Some(to) if to != &d.id => {
                            store.link_documents(&d.id, to, kind)?;
                            n += 1;
                        }
                        _ => eprintln!(
                            "rhebok: {} declares `{}: {}` which resolves to no unique document",
                            d.uri, meta_key, target
                        ),
                    }
                }
                if let Some(domain) = d.meta.get("domain").and_then(|v| v.as_str()) {
                    if !domain.is_empty() {
                        store.attach_source(&d.id, domain)?;
                    }
                }
                if let Some(project) = d.meta.get("project").and_then(|v| v.as_str()) {
                    if !project.is_empty() {
                        let first = Chunk::id(&d.id, 0);
                        store.mention_entity(&first, project, "project")?;
                    }
                }
            }
            Ok(n)
        })
    }

    /// Titles/filename stems that map to more than one document, and therefore
    /// resolve to nothing in `resolve_links` (an ambiguous wikilink fails CLOSED,
    /// same as an unresolvable one). Exists so the CLI can print a single summary
    /// line after indexing instead of leaving the drop invisible.
    ///
    /// Recomputes a candidate map rather than changing `resolve_links`'s
    /// `Result<usize>` signature, which Tasks 21 and 23 already depend on. Cost is
    /// one more scan of `all_doc_keys`, bounded by corpus size, run once per
    /// `index`/`add` invocation — not per document.
    ///
    /// NOT the same map any more, and the difference is a known blind spot.
    /// `resolve_links` also folds in each document's frontmatter `id`, which this
    /// cannot see: `all_doc_keys` does not project `meta`. So an `id` colliding
    /// with another document's title or stem makes that key unresolvable there
    /// while staying invisible here, and the CLI's ambiguity line will not
    /// mention it. Closing that would mean projecting `meta` through
    /// `all_doc_keys` — a wider change than the report is worth, and the
    /// frontmatter-relation case is separately reported by `resolve_links`'s own
    /// "resolves to no unique document" warning. Left as a documented gap rather
    /// than an unnoticed one.
    pub fn ambiguous_titles(&self) -> Result<Vec<String>> {
        let mut candidates: std::collections::HashMap<String, std::collections::HashSet<String>> =
            Default::default();
        for (id, title, uri) in self.store.all_doc_keys()? {
            let title = title.trim();
            if !title.is_empty() {
                candidates
                    .entry(title.to_lowercase())
                    .or_default()
                    .insert(id.clone());
            }
            if let Some(stem) = file_stem_of(&uri) {
                let stem = stem.trim();
                if !stem.is_empty() {
                    candidates
                        .entry(stem.to_lowercase())
                        .or_default()
                        .insert(id.clone());
                }
            }
        }
        let mut ambiguous: Vec<String> = candidates
            .into_iter()
            .filter(|(_, ids)| ids.len() > 1)
            .map(|(k, _)| k)
            .collect();
        ambiguous.sort();
        Ok(ambiguous)
    }
}

fn file_stem_of(uri: &str) -> Option<&str> {
    uri.rsplit('/').next().map(|file_name| {
        file_name
            .rsplit_once('.')
            .map_or(file_name, |(stem, _)| stem)
    })
}

fn only_unambiguous(
    candidates: std::collections::HashMap<String, std::collections::HashSet<String>>,
) -> std::collections::HashMap<String, String> {
    candidates
        .into_iter()
        .filter(|(_, ids)| ids.len() == 1)
        .filter_map(|(k, ids)| ids.into_iter().next().map(|id| (k, id)))
        .collect()
}
