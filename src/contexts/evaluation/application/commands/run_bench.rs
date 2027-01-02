use crate::contexts::evaluation::domain::bench_report::{
    golden_sha256, render_several, BenchReport, BenchTier, Provenance,
};
use crate::contexts::evaluation::domain::comparability::{comparability, Comparability};
use crate::contexts::evaluation::domain::first_result::{
    answer_rank, classify_first, render_first_results, FirstResult, FirstResultRow, IndexedDocument,
};
use crate::contexts::evaluation::domain::golden_set::{
    missing_uris, parse_golden, positive_cases, several_cases, Case, Golden,
};
use crate::contexts::evaluation::domain::hubs::{
    crowding_documents, hubness, render_hubs, HubReport,
};
use crate::contexts::evaluation::domain::origins::{origin_breakdown, origin_of, OriginSample};
use crate::contexts::evaluation::domain::recall::{recall_at_k_any, AbsentRow};
use crate::contexts::evaluation::domain::threshold::{
    recommend_threshold, separated_cleanly, spread, suggest_threshold, Recommendation, TierClasses,
    MIN_NEGATIVE_CASES,
};
use crate::contexts::evaluation::domain::trade_off::{
    candidate_thresholds, cheapest_clean_gate, pct, trade_off, trade_off_table, GateSamples,
};
use crate::contexts::evaluation::footprint;
use crate::contexts::evaluation::infrastructure::corpus_view::open_corpus;
use crate::contexts::evaluation::infrastructure::golden_file::{golden_path, read_golden_set};
use crate::contexts::evaluation::infrastructure::measure_hubs::{
    indexed_documents, times_returned, ASK_AT_MOST,
};
use crate::contexts::evaluation::infrastructure::measure_memory::memory_section;
use crate::contexts::evaluation::infrastructure::measure_several::{
    measure_several, without_graph,
};
use crate::contexts::evaluation::infrastructure::report_file::{
    read_report_full, report_path, write_report,
};
use crate::contexts::evaluation::infrastructure::score_absent::score_absent;
use crate::contexts::{memory, projects, retrieval};
use crate::shared::domain::config::{Config, Profile, Surface};
use crate::shared::domain::hit::Hit;
use crate::shared::infrastructure::project_scopes;
use anyhow::{Context, Result};

#[derive(Default)]
struct HookTierResults {
    first_results: Vec<FirstResultRow>,
    first_chunks: Vec<Option<String>>,
    expected: Vec<Vec<String>>,
    retrieved: Vec<Vec<String>>,
    answers: Vec<Vec<String>>,
}

impl HookTierResults {
    fn add(&mut self, case: &Case, hits: &[Hit]) {
        let answers = case.acceptable();
        let uris: Vec<String> = hits.iter().map(|h| h.uri.clone()).collect();
        if !case.is_negative() {
            let first = hits.first();
            self.first_results.push(FirstResultRow {
                query: case.query.clone(),
                first: first.map(|h| h.uri.clone()),
                source_type: first.map(|h| h.source_type.clone()),
                kind: match first {
                    None => FirstResult::Nothing,
                    Some(h) if h.memory.is_some() => FirstResult::Memory,
                    Some(h) => classify_first(&h.uri, &h.source_type, &answers),
                },
                answer_rank: answer_rank(&uris, &answers),
                hub: false,
            });
            self.first_chunks.push(first.map(|h| h.chunk_id.clone()));
            self.expected.push(answers.clone());
        }
        self.retrieved.push(uris);
        self.answers.push(answers);
    }

    fn measure_hubs(
        &mut self,
        retriever: &retrieval::Retriever,
        documents: &[IndexedDocument],
    ) -> Result<Option<HubReport>> {
        let Some(pack) = retriever.pack() else {
            return Ok(None);
        };
        let Some(returned) = times_returned(pack, retriever.scope(), ASK_AT_MOST)? else {
            return Ok(None);
        };
        let counts: Vec<u32> = returned.by_row.values().copied().collect();
        let Some(hubness) = hubness(&counts, returned.asked) else {
            return Ok(None);
        };
        for (row, chunk) in self.first_results.iter_mut().zip(&self.first_chunks) {
            row.hub = chunk
                .as_ref()
                .and_then(|id| pack.row_of(id))
                .and_then(|row| returned.by_row.get(&row))
                .is_some_and(|&times| times >= hubness.hub_from);
        }
        Ok(Some(HubReport {
            hubness,
            crowding: crowding_documents(&self.retrieved, &self.answers, 5, documents),
        }))
    }
}

fn documents_searched(retriever: &retrieval::Retriever) -> Result<Vec<IndexedDocument>> {
    match retriever.pack() {
        Some(pack) => indexed_documents(pack, retriever.scope()),
        None => Ok(Vec::new()),
    }
}

pub fn run(
    cfg: &Config,
    no_graph: bool,
    keep_footprint: bool,
    project: Option<&str>,
) -> Result<()> {
    let golden_file = golden_path();
    let golden_text = read_golden_set(&golden_file)?;
    let mut golden: Golden = parse_golden(&golden_text)
        .with_context(|| format!("could not parse `{}` as TOML", golden_file.display()))?;
    retrieval::ready_for_cli(cfg)?;
    let golden_queries: Vec<String> = golden.case.iter().map(|c| c.query.clone()).collect();
    let projects = project_scopes::all_projects(cfg);
    let unmeasured: Vec<&String> = projects
        .keys()
        .filter(|name| {
            !golden
                .case
                .iter()
                .any(|c| c.project.as_deref() == Some(name.as_str()))
        })
        .collect();
    let scope_project = match project {
        None => None,
        Some(name) => {
            let rules = projects.get(name).ok_or_else(|| {
                anyhow::anyhow!("`{name}` is not a project; `rhebok project list` shows them")
            })?;
            golden.case.retain(|c| c.project.as_deref() == Some(name));
            if golden.case.is_empty() {
                anyhow::bail!(
                    "project `{name}` has no golden cases, so it is UNMEASURED, not passing; \
                     add [[case]] entries with `project = \"{name}\"` to `{}`",
                    golden_file.display()
                );
            }
            Some(projects::Project {
                name: name.to_string(),
                root: Default::default(),
                origin: projects::Origin::Config,
                rules: rules.clone(),
            })
        }
    };

    if golden.case.is_empty() {
        anyhow::bail!(
            "`{}` has no [[case]] entries — nothing to benchmark",
            golden_file.display()
        );
    }

    // Hook weights: the headline output below is a suggested `[hook] threshold`,
    // and a threshold is only meaningful against the same weighted `relevance`
    // the hook will compare it to. Identical to the global table unless
    // `[hook.weights]` is set.
    // This sweeps ALL FIVE tiers below on one retriever, including tiers 2-4
    // which set `graph` — so it cannot use `retrieve_for`, which decides
    // store-vs-pack against a single profile (the hook's own default, tier 1,
    // which needs no graph). Forcing the decision against tier 4's profile
    // guarantees a store is opened regardless of what the hook itself is
    // configured to. Getting this wrong would not error loudly: a storeless
    // retriever's `search` returns `Err` for a graph tier, and the sweep below
    // swallows that into an empty hit list, so every one of tiers 2-4 would
    // silently report recall 0.0 — indistinguishable from a genuine miss.
    let retriever = retrieval::configured_for_profile(cfg, Surface::Hook, &Profile::tier(4))?;
    let wanted = retrieval::scopes_for(cfg, scope_project.as_ref())?;
    let retriever = retriever.with_scope(&Config::db_path(), &wanted);
    let footprint = match retriever.pack() {
        Some(pack) if !keep_footprint => footprint::in_pack(pack, &golden_queries)?,
        _ => footprint::Footprint::default(),
    };
    let retriever = retriever.excluding_rows(&footprint.rows).build()?;
    if !footprint.rows.is_empty() {
        println!(
            "left out {} chunks that quote a golden query, including every chunk of {} \
             session(s) that quote {} or more: the bench would otherwise score its own \
             footprint. --keep-footprint measures with them.\n",
            footprint.rows.len(),
            footprint.sessions.len(),
            footprint::WHOLE_SESSION_QUOTES
        );
    }
    if let Some(p) = &scope_project {
        println!(
            "scoped to project `{}`: {} of the index's rows, {} golden case(s)\n",
            p.name,
            retriever.scope().map_or(0, |s| s.len()),
            golden.case.len()
        );
    }

    // Recall is scored over the POSITIVE cases only; a case that should match
    // nothing has no document to find, so counting it would move recall for a
    // reason unrelated to retrieval quality. Its hits go to calibration below.
    let positives: Vec<&Case> = positive_cases(&golden.case);
    let expected: Vec<Vec<String>> = positives.iter().map(|c| c.acceptable()).collect();
    let negative_cases = golden.case.iter().filter(|c| c.is_negative()).count();

    // Fail loudly, not silently, when the golden set's documents were never
    // indexed: a golden case whose expected uri does not exist in the corpus
    // will report recall 0 forever and look identical to a genuine retrieval
    // miss. `tests/golden.toml` ships with two placeholder cases pointing at
    // `file:///notes/postgres.md` and `file:///notes/baking.md`; a user who
    // has not replaced them deserves a clear message, not a silently useless
    // table.
    //
    // The guard needs the corpus enumerated, and there are two ways not to get
    // it: no store at all, or a store that fails the read. Neither is the same
    // as "these documents are absent", and folding them into an empty list
    // with `.ok().unwrap_or_default()` makes the bench bail listing EVERY case
    // as missing — a store failure wearing the costume of a user error, told
    // to fix a golden set that was never wrong. When the corpus cannot be
    // enumerated the guard is SKIPPED and says so on stderr; the bench then
    // runs unguarded, which is what it did before the guard existed.
    //
    // Tier 4 reads its graph from `pack.graph` when the pack carries one, so
    // the retriever may have no store at all; the corpus is then listed from
    // a store opened here, only for this guard and the provenance counts.
    //
    // The (doc_id, uri) PAIRS are kept, not only the uris the guard needs. The
    // stage-attribution pass below reaches its hits through `Explain`, whose
    // `HitSummary` carries a `doc_id` and no uri, so telling an answer from a
    // negative there needs the reverse of this map. Throwing the ids away and
    // re-opening the store for them would enumerate the same table twice.
    let opened_for_corpus = match retriever.store() {
        Some(_) => None,
        None => open_corpus(cfg),
    };
    let corpus = retriever.store().or(opened_for_corpus.as_ref());
    let indexed_docs: Option<Vec<(String, String)>> = match corpus {
        None => {
            eprintln!(
                "rhebok: no store could be opened, so the golden set's uris cannot be\n\
                 checked against the corpus. A typo'd uri will score 0 and look like a\n\
                 retrieval miss."
            );
            None
        }
        Some(s) => match s.all_doc_uris() {
            Ok(uris) => Some(uris),
            Err(e) => {
                eprintln!(
                    "rhebok: could not list the corpus ({e}), so the golden set's uris cannot\n\
                     be checked. A typo'd uri will score 0 and look like a retrieval miss."
                );
                None
            }
        },
    };
    let missing = indexed_docs
        .as_ref()
        .map(|docs| {
            let uris: Vec<String> = docs.iter().map(|(_id, uri)| uri.clone()).collect();
            missing_uris(&golden.case, &uris)
        })
        .unwrap_or_default();
    if !missing.is_empty() {
        anyhow::bail!(
            "`{p}` references document(s) not found in the index:\n  {m}\n\n\
             Either index those documents first (`rhebok index`), or edit `{p}`\n\
             to reference documents that actually exist in your corpus. The shipped\n\
             golden file is a starting point, not a fixture — its two sample cases\n\
             (file:///notes/postgres.md, file:///notes/baking.md) will not exist unless\n\
             you created notes at those paths.",
            p = golden_file.display(),
            m = missing.join("\n  ")
        );
    }

    // What this run is measuring against, captured from the same store the
    // sweep below queries. `count_documents`/`count_chunks` return `Result`,
    // and the failure is kept as `None` rather than folded to 0 the way
    // `status_snapshot` folds it: a display path may render an uncounted store
    // as "0 documents", but a provenance record may not, because two runs that
    // both failed to count would then compare equal and be waved through.
    let (documents, chunks) = match corpus {
        Some(s) => (s.count_documents().ok(), s.count_chunks().ok()),
        None => (None, None),
    };
    let memories = memory::MemoryReader::at_default_root()
        .count_documents(cfg.embed.dimensions)
        .ok()
        .map(|n| n as usize);
    let provenance = Provenance {
        golden_sha256: golden_sha256(&golden_text),
        cases: golden.case.len(),
        documents,
        chunks,
        memories,
        no_graph: Some(no_graph),
        project: project.map(str::to_string),
        keep_footprint: Some(keep_footprint),
    };

    // The previous report is read BEFORE this run overwrites it, and the
    // verdict is printed ABOVE the table. Below the table it would be read
    // after the numbers had already been believed, and a paste that begins at
    // the table would drop it entirely — which is the failure mode that made
    // this a tool check instead of a paragraph in CLAUDE.md.
    let verdict = comparability(read_report_full().as_ref(), &provenance);
    match verdict.warning() {
        Some(w) => println!("{w}\n"),
        None => {
            if verdict == Comparability::Comparable {
                println!(
                    "comparable with the previous run: same golden set ({} cases), \
                     same corpus.\n",
                    provenance.cases
                );
            }
        }
    }

    println!(
        "{:<12} {:>10} {:>10} {:>10}",
        "tier", "recall@5", "p50 ms", "p95 ms"
    );

    let mut relevant_scores = Vec::new();
    let mut irrelevant_scores = Vec::new();
    let mut negative_scores = Vec::new();
    // One `GateSamples` per tier. The curve below is drawn from the HOOK's tier
    // alone, because that is the only tier the gate it sets will ever run at;
    // the pooled distributions keep their five-tier meaning so they still
    // describe the two numbers `recommend_threshold` prints.
    let mut per_tier_samples: Vec<GateSamples> = Vec::new();
    let mut per_tier: Vec<TierClasses> = Vec::new();
    let mut origin_samples: Vec<OriginSample> = Vec::new();
    let mut origin_ms: u128 = 0;
    let mut hook_results = HookTierResults::default();
    let mut report: Vec<BenchTier> = Vec::new();

    // Where the stage-attribution pass runs, and why at one tier only. It needs
    // a SECOND query per case: `search_explained` carries the stage traces, but
    // its `HitSummary` has no uri, so it cannot also drive the recall table
    // above — and routing the shipped recall metric through a doc_id -> uri
    // translation would hide a whole class of disagreement behind a lookup.
    // Running it at all five tiers would therefore roughly double this tool's
    // wall clock. The gate being calibrated belongs to the hook, and the hook
    // runs exactly one tier.
    let hook_tier = cfg.quality_for(Surface::Hook);
    let hook_tokens = cfg.surface(Surface::Hook).max_tokens;
    let hook_gate = HookGate::of(cfg);
    // uri -> doc_id, the reverse of the enumeration the guard above used. Empty
    // when the corpus could not be enumerated, which switches attribution off
    // rather than letting it silently classify every hit as a non-answer.
    let uri_to_doc: std::collections::HashMap<String, String> = indexed_docs
        .map(|docs| {
            docs.into_iter()
                .map(|(id, uri)| (uri, id))
                .collect::<std::collections::HashMap<_, _>>()
        })
        .unwrap_or_default();

    for tier in 0..=4u8 {
        let profile = if no_graph {
            without_graph(cfg.with_reranking(Profile::tier(tier)))
        } else {
            cfg.with_reranking(Profile::tier(tier))
        };
        let mut all_uris = Vec::new();
        let mut timings = Vec::new();
        let mut samples = GateSamples::default();
        let mut absent_rows: Vec<AbsentRow> = Vec::new();
        let mut unreranked: Vec<String> = Vec::new();

        for case in golden.case.iter().filter(|c| !c.needs_several()) {
            let t0 = std::time::Instant::now();
            let (hits, found) = retriever
                .search_with_report(&case.query, &profile)
                .unwrap_or_default();
            unreranked.extend(found.rerank_unavailable);
            timings.push(t0.elapsed().as_millis() as u64);
            if tier == hook_tier {
                hook_results.add(case, &hits);
            }

            let want = case.acceptable();
            // The best hit of this case's OWN class at this tier. `None` when
            // the case returned nothing of that class — a retrieval miss, which
            // no threshold can be charged for.
            let mut best_answer: Option<f32> = None;
            let mut best_negative: Option<f32> = None;
            for h in &hits {
                // Calibrate against `relevance` — the field the hook's gate
                // actually compares. Calibrating on `score` would derive a
                // threshold for a scale nothing tests against.
                if case.is_negative() {
                    // Nothing should have answered this query, so every hit is
                    // irrelevant by construction rather than by assumption.
                    negative_scores.push(h.relevance.value());
                    samples.negative_hits.push(h.relevance.value());
                    best_negative = Some(
                        best_negative
                            .map_or(h.relevance.value(), |b: f32| b.max(h.relevance.value())),
                    );
                } else if want.contains(&h.uri) {
                    relevant_scores.push(h.relevance.value());
                    samples.answer_hits.push(h.relevance.value());
                    best_answer = Some(
                        best_answer
                            .map_or(h.relevance.value(), |b: f32| b.max(h.relevance.value())),
                    );
                } else {
                    irrelevant_scores.push(h.relevance.value());
                }
            }
            if let Some(b) = best_answer {
                samples.answer_case_best.push(b);
            }
            if let Some(b) = best_negative {
                samples.negative_case_best.push(b);
            }
            if !case.expect_absent.is_empty() {
                absent_rows.extend(score_absent(
                    &case.query,
                    &hits,
                    &case.expect_absent,
                    hook_gate.value,
                    cfg.hook.max_tokens,
                ));
            }

            if !case.is_negative() {
                all_uris.push(hits.iter().map(|h| h.uri.clone()).collect::<Vec<_>>());
                // Same list, carrying the relevance the gate compares, so the
                // curve's recall column can re-score it under each candidate.
                samples.ranked.push(
                    hits.iter()
                        .map(|h| (h.uri.clone(), h.relevance.value()))
                        .collect(),
                );
            }

            // Stage attribution. Deliberately OUTSIDE `timings`: p50 and p95
            // must stay a measurement of the pipeline, not of this tool.
            if tier == hook_tier && !uri_to_doc.is_empty() {
                let t1 = std::time::Instant::now();
                if let Ok(ex) = retriever.search_explained(&case.query, &profile, 0.0, hook_tokens)
                {
                    let stage = |name: &str| -> std::collections::HashSet<String> {
                        ex.stages
                            .iter()
                            .filter(|s| s.name == name)
                            .flat_map(|s| s.hits.iter().map(|h| h.chunk_id.clone()))
                            .collect()
                    };
                    let (vec_ids, kw_ids, graph_ids) =
                        (stage("vector"), stage("bm25"), stage("graph"));
                    let want_docs: std::collections::HashSet<String> = want
                        .iter()
                        .filter_map(|uri| uri_to_doc.get(uri).cloned())
                        .collect();
                    let negative = case.is_negative();
                    for h in &ex.fused {
                        // The same two classes as the pools above, reached
                        // through doc_id because `HitSummary` carries no uri.
                        // A positive case's non-target hits are dropped: they
                        // are not what the gate is calibrated against.
                        if !negative && !want_docs.contains(&h.doc_id) {
                            continue;
                        }
                        origin_samples.push(OriginSample {
                            relevance: h.relevance,
                            origin: origin_of(&h.chunk_id, &vec_ids, &kw_ids, &graph_ids),
                            negative,
                        });
                    }
                }
                origin_ms += t1.elapsed().as_millis();
            }
        }

        per_tier.push(TierClasses {
            tier: profile.name.to_string(),
            answer_hits: samples.answer_hits.len(),
            min_answer: samples.answer_hits.iter().copied().reduce(f32::min),
            negative_hits: samples.negative_hits.len(),
            max_negative: samples.negative_hits.iter().copied().reduce(f32::max),
        });
        per_tier_samples.push(samples);

        timings.sort_unstable();
        let p = |q: f64| {
            timings
                .get(((timings.len() as f64 - 1.0) * q) as usize)
                .copied()
                .unwrap_or(0)
        };
        // `recall_at_k_any`, not `recall_at_k`: `expected` now carries EVERY
        // acceptable document per case. The persisted report and the printed
        // table share this one value, so the dashboard cannot show a different
        // number from the table it was computed beside.
        let recall = recall_at_k_any(&all_uris, &expected, 5);
        report.push(BenchTier {
            tier: profile.name.to_string(),
            recall_at_5: recall,
            p50_ms: p(0.50),
            p95_ms: p(0.95),
            absent: absent_rows,
        });
        println!(
            "{:<12} {:>10.2} {:>10} {:>10}",
            profile.name,
            recall,
            p(0.50),
            p(0.95)
        );
        if let Some(warning) = unreranked_warning(&unreranked, timings.len()) {
            println!("{warning}");
        }
    }

    if !golden.memory_case.is_empty() {
        match memory_section(cfg, &golden.memory_case, cfg.hook.threshold) {
            Ok(s) => println!("{s}"),
            Err(e) => eprintln!("rhebok: memory section skipped — {e:#}"),
        }
    }

    let several = several_cases(&golden.case);
    let several_rows = if several.is_empty() {
        Vec::new()
    } else if uri_to_doc.is_empty() {
        eprintln!(
            "rhebok: questions that need several notes were skipped — the corpus could not be listed"
        );
        Vec::new()
    } else {
        let measured = retrieval::configured_for_profile(cfg, Surface::Mcp, &Profile::tier(4))
            .map(|r| r.with_scope(&Config::db_path(), &wanted))
            .and_then(|r| Ok(r.excluding_rows(&footprint.rows).build()?))
            .and_then(|r| measure_several(cfg, &r, &several, no_graph, &uri_to_doc));
        match measured {
            Ok(rows) => {
                print!("{}", render_several(&rows));
                rows
            }
            Err(e) => {
                eprintln!("rhebok: questions that need several notes were skipped — {e:#}");
                Vec::new()
            }
        }
    };

    // Per case, never averaged. A run where `expect_absent` improves while the
    // historical cases regress is the feature FAILING, and an aggregate reports
    // it as a win.
    // `.get`, not `[]`. `Config::quality_for` does NOT clamp — only
    // `Profile::tier` does — so `[hook] quality = 9` in a config file reaches
    // here as 9 and indexes past a 5-element vector. That is a panic in a
    // measurement tool, after it has already printed its table. The sibling
    // read further down already uses `.get` for the same reason.
    let hook_rows: &[AbsentRow] = report
        .get(hook_tier as usize)
        .map(|t| t.absent.as_slice())
        .unwrap_or(&[]);
    if !hook_rows.is_empty() {
        println!("\nexpect_absent at tier {hook_tier} (the tier the hook queries):");
        println!("  {:<44} {:<9} ungated rank", "query", "injected");
        for r in hook_rows {
            let q: String = r.query.chars().take(42).collect();
            println!(
                "  {:<44} {:<9} {}",
                q,
                if r.injected { "YES" } else { "no" },
                r.rank
                    .map_or("not retrieved".to_string(), |n| n.to_string())
            );
        }
        println!(
            "  NOTE: recall above is UNGATED; this table is GATED. They answer \
             different questions and do not contradict each other."
        );
    }

    let hubs = if hook_results.retrieved.is_empty() {
        None
    } else {
        println!("\nwhat comes first, at tier {hook_tier} (the tier the hook queries)");
        let documents = documents_searched(&retriever).unwrap_or_else(|e| {
            eprintln!("rhebok: could not list the documents searched — {e:#}");
            Vec::new()
        });
        print!(
            "{}",
            render_first_results(
                &hook_results.first_results,
                &hook_results.expected,
                &documents
            )
        );
        println!("\nhubs: chunks that are near everything, so they come back for anything");
        match hook_results.measure_hubs(&retriever, &documents) {
            Ok(Some(measured)) => {
                print!(
                    "{}",
                    render_hubs(
                        &measured.hubness,
                        &hook_results.first_results,
                        &measured.crowding,
                        hook_results.retrieved.len()
                    )
                );
                Some(measured)
            }
            Ok(None) => {
                println!("  hubs were not measured: the index has too few chunks or no vectors");
                None
            }
            Err(e) => {
                eprintln!("rhebok: hubs were not measured — {e:#}");
                None
            }
        }
    };

    // Best-effort: a bench that cannot persist its table still prints it.
    // Provenance is written WITH the table and never separately — a table on
    // disk with no record of what produced it is the state `parse_report` has
    // to tolerate, not one this binary should create.
    if let Err(e) = write_report(&BenchReport {
        provenance: Some(provenance),
        tiers: report,
        several: several_rows,
        first_results: hook_results.first_results,
        hubs,
    }) {
        eprintln!("rhebok: could not write {}: {e}", report_path().display());
    }

    // The old `suggest_threshold`/`separated_cleanly` pair has not been deleted
    // — it moved into the `TooFewNegatives` arm below, which is the only arm a
    // golden set with no `expect_none` cases can reach. That is what keeps the
    // output for the live 196-case set what it was.
    match recommend_threshold(&relevant_scores, &negative_scores, negative_cases) {
        Recommendation::Calibrated {
            threshold,
            min_relevant,
            max_negative,
            negative_cases,
        } => println!(
            "\nsuggested hook threshold: {threshold:.2}\n  \
             measured over {negative_cases} negative case(s): answers scored down to \
             {min_relevant:.3},\n  \
             queries that should match nothing scored up to {max_negative:.3}.\n  \
             add to {}:\n  {}\n  {} = {threshold:.2}",
            Config::config_path().display(),
            hook_gate.table,
            hook_gate.key,
        ),
        Recommendation::Overlapping {
            keep,
            min_relevant,
            max_negative,
            negative_cases,
        } => println!(
            "\nno separator: over {negative_cases} negative case(s), queries that should\n\
             match nothing scored up to {max_negative:.3} while real answers scored down to\n\
             {min_relevant:.3}. Any gate that admits the answers admits the noise, so the\n\
             default of {keep:.2} stands until the corpus or the ranking changes."
        ),
        Recommendation::TooFewNegatives {
            keep,
            negative_cases,
        } => {
            // No calibration is possible, so report the in-corpus classes for
            // what they are worth and say plainly what is missing. The
            // "irrelevant" class here is every non-target hit of a positive
            // case, which in a cross-linked vault is mostly still on topic —
            // it overlaps by construction, and more positive cases only
            // lengthen both tails.
            let suggested = suggest_threshold(&relevant_scores, &irrelevant_scores);
            if separated_cleanly(&relevant_scores, &irrelevant_scores) {
                println!(
                    "\nsuggested hook threshold: {suggested:.2}\n  add to {}:\n  {}\n  {} = {suggested:.2}",
                    Config::config_path().display(),
                    hook_gate.table,
                    hook_gate.key,
                );
            } else {
                println!(
                    "\nrelevant and irrelevant results overlap on this corpus, so there is no\n\
                     clean separator to recommend. Keeping the default of {suggested:.2}.\n\
                     Add more cases to {} — a handful of notes cannot separate them.",
                    golden_file.display()
                );
            }
            println!(
                "\nthe gate itself is uncalibrated: {negative_cases} of the cases in {p} assert\n\
                 that nothing should match, and it takes {need} to measure a separator. Without\n\
                 them \"irrelevant\" means every non-target hit, most of which are still on topic.\n\
                 Add cases like:\n\n\
                 [[case]]\n\
                 query = \"something your corpus genuinely has no answer for\"\n\
                 expect_none = true\n\n\
                 Until then the shipped default of {keep:.2} is unvalidated, not wrong.",
                p = golden_file.display(),
                need = MIN_NEGATIVE_CASES,
            );
        }
    }

    // The evidence under the verdict above.
    //
    // `Recommendation` answers ONE question and, when the classes overlap,
    // prints a minimum and a maximum and stops. Two single samples out of
    // hundreds are not something a reader can choose a gate from, and choosing
    // one is the whole job. What follows describes the same two pools instead
    // of reducing them, says which TIER each of those two extremes came from,
    // splits both classes by the stage that produced the hit, and finally
    // prices every candidate gate on both sides at once.
    //
    // Printed only when both classes actually produced hits. A golden set with
    // no `expect_none` cases reaches `TooFewNegatives` above and gets exactly
    // the output it got before.
    if !relevant_scores.is_empty() && !negative_scores.is_empty() {
        println!("\nwhat the gate is separating, pooled over all five tiers");
        println!(
            "  answers   = every hit on a document a positive case accepts\n  \
             negatives = every hit returned for a case asserting `expect_none`\n  \
             both weighted exactly as the hook's gate reads them"
        );
        println!(
            "\n  {:<10} {:>6} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8}",
            "class", "n", "min", "p10", "p25", "p50", "p75", "p90", "max"
        );
        for (name, v) in [
            ("answers", &relevant_scores),
            ("negatives", &negative_scores),
        ] {
            if let Some(s) = spread(v) {
                println!(
                    "  {:<10} {:>6} {:>8.3} {:>8.3} {:>8.3} {:>8.3} {:>8.3} {:>8.3} {:>8.3}",
                    name, s.n, s.min, s.p10, s.p25, s.p50, s.p75, s.p90, s.max
                );
            }
        }

        println!(
            "\n  which tier each of those extremes came from — the hook runs tier {hook_tier}\n  \
             {:<12} {:>8} {:>9} {:>10} {:>9}",
            "tier", "answers", "lowest", "negatives", "highest"
        );
        for t in &per_tier {
            let fmt = |v: Option<f32>| match v {
                Some(x) => format!("{x:.3}"),
                None => "-".to_string(),
            };
            println!(
                "  {:<12} {:>8} {:>9} {:>10} {:>9}",
                t.tier,
                t.answer_hits,
                fmt(t.min_answer),
                t.negative_hits,
                fmt(t.max_negative)
            );
        }

        if origin_samples.is_empty() {
            println!(
                "\n  stage attribution was skipped: the corpus could not be enumerated, so a\n  \
                 hit's doc_id could not be matched to the documents a case accepts."
            );
        } else {
            println!(
                "\n  what produced each hit, at tier {hook_tier} only (cost {origin_ms} ms)\n  \
                 `vector` measured its own cosine and returned the chunk because of it;\n  \
                 `keyword` and `graph` had one backfilled afterwards by the measure stage.\n\n  \
                 {:<10} {:<13} {:>6} {:>8} {:>8} {:>8}",
                "class", "origin", "n", "min", "p50", "max"
            );
            for (class, negative) in [("answers", false), ("negatives", true)] {
                for (origin, s) in origin_breakdown(&origin_samples, negative) {
                    println!(
                        "  {:<10} {:<13} {:>6} {:>8.3} {:>8.3} {:>8.3}",
                        class,
                        origin.label(),
                        s.n,
                        s.min,
                        s.p50,
                        s.max
                    );
                }
            }
        }

        // The curve, at the hook's own tier. Pooling five tiers here would
        // price a gate against four configurations it will never run at — and
        // the tier table above shows those four disagreeing about where the
        // answer floor is.
        if let Some(samples) = per_tier_samples.get(hook_tier as usize) {
            let curve = trade_off(samples, &expected, &candidate_thresholds());
            println!(
                "\nthreshold trade-off at tier {hook_tier}, the tier the hook queries\n  \
                 hits are what the gate compares; cases are what a user notices. An answer\n  \
                 spread over four chunks loses nothing when its weakest chunk is cut, and a\n  \
                 negative case injects noise once however many of its hits clear the bar.\n  \
                 Case denominators count only cases that retrieved something of that class\n  \
                 at all, so a retrieval miss is never charged to the threshold. recall@5 is\n  \
                 an APPROXIMATION, not a bound: the real pipeline gates before diversity\n  \
                 selection, so MMR renormalises a different pool. Measured against it at\n  \
                 eight gates, this column matched at seven and was 0.015 high at one.\n"
            );
            print!("{}", trade_off_table(&curve));
            match cheapest_clean_gate(&curve) {
                Some(r) => println!(
                    "  the lowest gate on this ladder that injects into no negative case is \
                     {:.2};\n  it costs {} of {} answer case(s) ({}) and takes recall@5 from \
                     {:.2} to {:.2}.",
                    r.threshold,
                    r.answer_cases_lost,
                    curve.answer_cases,
                    pct(r.answer_cases_lost, curve.answer_cases).trim(),
                    curve
                        .rows
                        .first()
                        .map(|f| f.recall_at_5)
                        .unwrap_or(r.recall_at_5),
                    r.recall_at_5,
                ),
                None => println!(
                    "  no gate on this ladder shuts every negative case out: the highest \
                     candidate\n  ({:.2}) still admits {} of {}.",
                    curve.rows.last().map(|r| r.threshold).unwrap_or(0.0),
                    curve
                        .rows
                        .last()
                        .map(|r| r.negative_cases_injected)
                        .unwrap_or(0),
                    curve.negative_cases,
                ),
            }
        }
    }

    if project.is_none() && !unmeasured.is_empty() {
        let names: Vec<&str> = unmeasured.iter().map(|n| n.as_str()).collect();
        println!(
            "\nunmeasured projects (no golden case names them): {}",
            names.join(", ")
        );
    }
    Ok(())
}

struct HookGate {
    value: f32,
    table: &'static str,
    key: &'static str,
}

impl HookGate {
    fn of(cfg: &Config) -> Self {
        if cfg.rerank.is_on() {
            HookGate {
                value: cfg.rerank.hook_threshold,
                table: "[rerank]",
                key: "hook_threshold",
            }
        } else {
            HookGate {
                value: cfg.hook.threshold,
                table: "[hook]",
                key: "threshold",
            }
        }
    }
}

fn unreranked_warning(reasons: &[String], questions: usize) -> Option<String> {
    let first = reasons.first()?;
    Some(format!(
        "  NOT RERANKED for {} of {questions} questions, which kept the usual order: {first}",
        reasons.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tier_the_reranker_skipped_says_how_often_and_why() {
        assert_eq!(unreranked_warning(&[], 9), None);
        let warning = unreranked_warning(&["timed out".into(), "refused".into()], 9).unwrap();
        assert!(warning.contains("2 of 9 questions"), "{warning}");
        assert!(warning.contains("timed out"), "{warning}");
    }

    #[test]
    fn the_suggested_gate_is_the_one_the_hook_reads() {
        let mut cfg = Config::default();
        assert_eq!(HookGate::of(&cfg).table, "[hook]");
        cfg.rerank.url = "http://127.0.0.1:8088".into();
        assert_eq!(HookGate::of(&cfg).table, "[rerank]");
        assert_eq!(HookGate::of(&cfg).value, cfg.rerank.hook_threshold);
    }
}
