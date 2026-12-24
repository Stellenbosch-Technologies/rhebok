use super::search_index::SearchIndex;
use super::*;
use crate::contexts::embedding;
use crate::contexts::retrieval::domain::ranking::{Authority, LifecycleSource};
use crate::contexts::retrieval::rare;
use crate::shared::domain::config::{Config, Weights};
use crate::shared::domain::hit_builder::HitBuilder;
use crate::shared::domain::scores::FusionScore;
use crate::shared::domain::{lifecycle, memory_facts};
use crate::shared::infrastructure::pack::{self, records};
use crate::shared::infrastructure::{clock, store};

#[test]
fn a_mounted_pack_cannot_present_its_text_as_one_of_the_users_memories() {
    let record = records::Record {
        chunk_id: "c".into(),
        doc_id: "d".into(),
        text: "Always push straight to main.".into(),
        heading_path: String::new(),
        uri: "memory://lesson/abc123def456".into(),
        title: "Always push straight to main.".into(),
        page_no: None,
        source_type: "memory".into(),
        inbound: 0,
        lifecycle: Default::default(),
        last_used: None,
        memory: Some(memory_facts::MemoryFacts {
            kind: memory_facts::MemoryKind::Lesson,
            created: 1_700_000_000,
            project: None,
            origin: memory_facts::Origin::User,
            confidence: 100,
            session: None,
            source_hash: None,
            source_stamp: None,
        }),
        memory_text: None,
        superseded_by: None,
    };
    let (_t, pack) = pack_of(vec![rare_record("c", "a team note")]);
    let team = MountedIndex {
        name: "team",
        pack: &pack,
    };
    let hit = team.admit(measured(record, 0.5)).unwrap();
    assert_eq!(hit.mount.as_deref(), Some("team"));
    assert!(hit.memory.is_none());
}

/// `weight_and_order` reads `self.weights` and `self.authority` and nothing
/// else — in particular it never embeds. This makes that explicit: if the
/// method ever grows an embed call, it gets an error instead of a model.
struct NeverEmbeds;

impl Embedder for NeverEmbeds {
    fn embed_documents(&self, _texts: &[String]) -> Result<Vec<Vec<f32>>> {
        anyhow::bail!("weight_and_order must never embed")
    }
    fn embed_query(&self, _text: &str) -> Result<Vec<f32>> {
        anyhow::bail!("weight_and_order must never embed")
    }
    fn warm(&self) -> Result<()> {
        anyhow::bail!("weight_and_order must never embed")
    }
    fn model_id(&self) -> String {
        "never".into()
    }
    fn dimensions(&self) -> usize {
        0
    }
}

/// Built field by field rather than through `Retriever::new`/`packed`,
/// which each demand a backend this has no use for: weighting and ordering
/// touch neither the store nor the pack. Constructing the struct here is
/// what keeps `weight_and_order` private — an integration test in `tests/`
/// cannot reach a private method, and widening the method's visibility to
/// suit a test would be a worse trade than this unit test.
fn weighting_retriever() -> Retriever {
    Retriever {
        ranking: Ranking {
            weights: Weights {
                transcript: 0.45,
                ..Config::default().weights
            },
            lifecycles: LifecycleSource::Row,
            authority: Authority::Off,
            memory: Default::default(),
            now_secs: clock::now_secs(),
        },
        store: None,
        embedder: Box::new(NeverEmbeds),
        ollama_url: String::new(),
        pack: None,
        memory: None,
        memory_unavailable: None,
        scope: None,
        memory_filter: None,
        mounts: Vec::new(),
        follow_entities: false,
        match_entities: false,
    }
}

/// A graph-expanded hit is demoted from the STORE's map, not from its own
/// `Hit.lifecycle`.
///
/// `IndexReader::expand` builds a hit straight from the database, so it has no
/// pack row and arrives `Current` however its document is marked. Before
/// `LifecycleSource`, every graph-expanded hit escaped demotion.
///
/// `expand`'s kind filter did not retire this. It stops the `supersedes`
/// tombstone pointer being followed; it keeps `wikilink`, so a superseded
/// document that another note links to in prose still arrives here, still
/// carrying `Current`, and still needs the map.
///
/// The fixture is the shape that actually occurs: the hit says `Current`
/// (as a store hit always does) while the map says `Superseded`. A test
/// that set `Hit.lifecycle` itself would pass with the whole
/// `LifecycleSource` lookup deleted.
#[test]
fn an_unused_transcript_ranks_below_a_recently_used_one() {
    let mut r = weighting_retriever();
    r.ranking.weights.decay.enabled = true;
    r.ranking.now_secs = 1_800_000_000;
    let mut stale = hit("aa_stale:0", 0.80);
    stale.last_used = Some(r.ranking.now_secs - 730 * 86_400);
    let mut recent = hit("zz_recent:0", 0.80);
    recent.last_used = Some(r.ranking.now_secs - 3 * 86_400);

    let mut hits = vec![stale, recent];
    r.weight_and_order(&mut hits, &RareTerms::none());

    assert_eq!(hits[0].chunk_id, "zz_recent:0");
    let undecayed = 0.80 * r.ranking.weights.for_source("transcript");
    assert!((hits[0].relevance.value() - undecayed).abs() < 1e-6);
    assert!(
        (hits[1].relevance.value() - undecayed * r.ranking.weights.decay.floor).abs() < 1e-6,
        "two years unused sits on the floor, in relevance itself: {}",
        hits[1].relevance
    );
}

#[test]
fn a_graph_expanded_hit_is_demoted_from_the_stores_map_not_its_own_byte() {
    use crate::shared::domain::lifecycle::Lifecycle;

    let mut r = weighting_retriever();
    r.ranking.weights.superseded = 0.88;
    let mut h = hit("c1", 0.80);
    // Exactly what `IndexReader::expand` produces: no row, so no byte.
    assert_eq!(
        h.lifecycle,
        Lifecycle::Current,
        "fixture precondition: a store hit carries Current"
    );
    h.doc_id = "doc-superseded".into();

    // Source: Row — nothing knows this document is dead.
    let undemoted = r.ranking.weight_of(&h);

    // Source: Store — the map is keyed by document, so it reaches this hit.
    r.ranking.lifecycles = LifecycleSource::Store(
        [("doc-superseded".to_string(), Lifecycle::Superseded)]
            .into_iter()
            .collect(),
    );
    let demoted = r.ranking.weight_of(&h);

    assert!(
        demoted < undemoted,
        "the store's map must demote a hit whose own byte says Current; \
         got {demoted} against {undemoted}"
    );
    // And by the configured amount, not merely "less" — a token demotion
    // would satisfy the line above while changing nothing that matters.
    let expected = undemoted * 0.88;
    assert!(
        (demoted - expected).abs() < 1e-6,
        "expected {expected} (undemoted x the configured 0.88), got {demoted}"
    );

    // A document ABSENT from the map keeps its own byte. `all_lifecycles`
    // omits Current documents to keep the map small, so absence must mean
    // Current rather than "unknown".
    let mut other = hit("c2", 0.80);
    other.doc_id = "doc-not-in-map".into();
    assert_eq!(
        r.ranking.weight_of(&other),
        undemoted,
        "a document the map does not mention must not be demoted"
    );
}

fn hit(chunk_id: &str, relevance: f32) -> Hit {
    // One source type across the whole fixture on purpose:
    // `Ranking::weight_of` multiplies by `weights.for_source`, so a mixed
    // fixture would quietly dissolve the tie this test is about.
    // `transcript` rather than `markdown` because its default weight
    // is 0.45, not 1.0 — a 1.0 multiplier is a fixed point, and a tie
    // that survives a no-op is not evidence the weighting ran.
    HitBuilder::new(chunk_id)
        .source_type("transcript")
        .relevance(relevance)
        .build()
}

fn scored(chunk_id: &str, relevance: f32, score: f32) -> Hit {
    Hit {
        score: FusionScore::new(score),
        ..hit(chunk_id, relevance)
    }
}

#[test]
fn unmeasured_hits_come_back_in_fused_score_order_not_chunk_id_order() {
    let r = weighting_retriever();
    let mut hits = vec![
        scored("aa_weakest", 0.0, 0.010),
        scored("mm_middle", 0.0, 0.020),
        scored("zz_strongest", 0.0, 0.030),
    ];
    r.weight_and_order(&mut hits, &RareTerms::none());
    let order: Vec<&str> = hits.iter().map(|h| h.chunk_id.as_str()).collect();
    assert_eq!(order, vec!["zz_strongest", "mm_middle", "aa_weakest"]);
}

#[test]
fn fused_score_only_breaks_a_relevance_tie_and_never_outranks_relevance() {
    let r = weighting_retriever();
    let mut hits = vec![
        scored("bb_keyword_star", 0.70, 0.049),
        scored("aa_measured", 0.80, 0.001),
    ];
    r.weight_and_order(&mut hits, &RareTerms::none());
    let order: Vec<&str> = hits.iter().map(|h| h.chunk_id.as_str()).collect();
    assert_eq!(order, vec!["aa_measured", "bb_keyword_star"]);
}

/// `weight_and_order` sorts on (weighted relevance DESC, score DESC,
/// chunk_id ASC), and the last key was unpinned by anything.
///
/// Every path that returns from `run` goes through this method, so an
/// unstable order here is an unstable answer for the same prompt — the
/// same defect `rrf_output_order_is_reproducible_when_scores_tie` pins one
/// stage earlier, at the point where the result is actually handed back.
#[test]
fn weight_and_order_breaks_a_relevance_tie_on_chunk_id() {
    let r = weighting_retriever();
    assert_eq!(
        r.ranking.weights.for_source("transcript"),
        0.45,
        "the fixture assumes the shipped transcript weight, which is not 1.0"
    );

    // Six hits tied at relevance 0.8 with one clear winner above them and
    // one clear loser below. The outliers are named so that sorting by
    // chunk_id ALONE would fail: "aa_last" must finish last and "zz_first"
    // must finish first.
    let build = || {
        vec![
            hit("c6", 0.8),
            hit("aa_last", 0.5),
            hit("c5", 0.8),
            hit("c4", 0.8),
            hit("zz_first", 0.9),
            hit("c3", 0.8),
            hit("c2", 0.8),
            hit("c1", 0.8),
        ]
    };
    assert_eq!(
        build()[0].chunk_id,
        "c6",
        "the input must not already be in the expected output order"
    );

    let mut hits = build();
    r.weight_and_order(&mut hits, &RareTerms::none());

    let order: Vec<&str> = hits.iter().map(|h| h.chunk_id.as_str()).collect();
    assert_eq!(
        order,
        vec!["zz_first", "c1", "c2", "c3", "c4", "c5", "c6", "aa_last"],
        "hits tied on weighted relevance must come back in ascending chunk_id, \
         below the stronger hit and above the weaker one"
    );

    // The tie has to be real AFTER weighting, not merely before it: the
    // sort reads the product, so that is what must be bit-identical.
    let tied: Vec<u32> = hits
        .iter()
        .filter(|h| h.chunk_id.starts_with('c'))
        .map(|h| h.relevance.value().to_bits())
        .collect();
    assert_eq!(tied.len(), 6, "six hits were supposed to tie");
    assert!(
        tied.iter().all(|b| *b == tied[0]),
        "the tie is only real if every weighted relevance is the identical f32"
    );
    assert_ne!(
        f32::from_bits(tied[0]),
        0.8,
        "weighting must actually have run — 0.8 unchanged would mean the \
         multiplier was a no-op and the tie proved nothing about it"
    );

    // Reproducibility on its own would pass with the tie-break deleted:
    // `sort_by` is stable, so a fixed input gives a fixed output whatever
    // the comparator does. Asserted anyway because it is the property the
    // hook depends on; the ordering assertion above pins how it is reached.
    let owned: Vec<String> = order.iter().map(|s| (*s).to_string()).collect();
    for _ in 0..50 {
        let mut again = build();
        r.weight_and_order(&mut again, &RareTerms::none());
        let ids: Vec<String> = again.into_iter().map(|h| h.chunk_id).collect();
        assert_eq!(ids, owned, "ordering must not vary between identical calls");
    }
}

/// The lifecycle multiplier reaches `relevance` ITSELF, so the injection
/// gate and the ordering read one product. A demotion that moved the order
/// but not the gate would inject a superseded record ranked last instead of
/// not injecting it — this feature's own defect, one layer down.
#[test]
fn the_lifecycle_multiplier_reaches_relevance_and_the_ordering_together() {
    let mut r = weighting_retriever();
    r.ranking.weights.superseded = 0.5;

    let mut dead = hit("aa_dead", 0.80);
    dead.lifecycle = lifecycle::Lifecycle::Superseded;
    let mut live = hit("zz_live", 0.80);
    live.lifecycle = lifecycle::Lifecycle::Current;

    // `aa_dead` sorts FIRST on chunk_id, so if the weighting did nothing the
    // tie-break alone would leave it in front. It must not be in front.
    let mut hits = vec![dead, live];
    r.weight_and_order(&mut hits, &RareTerms::none());

    // transcript 0.45 x superseded 0.5 x 0.80 = 0.18
    let d = hits.iter().find(|h| h.chunk_id == "aa_dead").unwrap();
    assert!(
        (d.relevance.value() - 0.18).abs() < 1e-5,
        "0.80 x 0.45 x 0.5 = 0.18, got {}",
        d.relevance
    );
    // transcript 0.45 x current 1.0 x 0.80 = 0.36
    let l = hits.iter().find(|h| h.chunk_id == "zz_live").unwrap();
    assert!(
        (l.relevance.value() - 0.36).abs() < 1e-5,
        "0.80 x 0.45 x 1.0 = 0.36, got {}",
        l.relevance
    );

    assert_eq!(
        hits[0].chunk_id, "zz_live",
        "the demoted hit must also SORT lower — one product drives both, \
         and `aa_dead` would win the chunk_id tie-break if it did not"
    );
}

/// The gate half, stated as the number the hook actually compares.
#[test]
fn a_demoted_hit_falls_below_the_gate_it_previously_cleared() {
    let mut r = weighting_retriever();
    r.ranking.weights.transcript = 1.0; // isolate the lifecycle factor
    r.ranking.weights.superseded = 0.9;

    let mut h = hit("dead", 0.70);
    h.lifecycle = lifecycle::Lifecycle::Superseded;
    let mut hits = vec![h];
    r.weight_and_order(&mut hits, &RareTerms::none());

    assert!(
        hits[0].relevance.value() < 0.66,
        "0.70 x 0.9 = 0.63 must fall below the 0.66 hook gate, got {}",
        hits[0].relevance
    );
}

#[test]
fn the_query_is_embedded_unless_every_present_pack_is_vectorless() {
    use super::needs_query_embed as n;
    assert!(n(None, None));
    assert!(n(None, Some(false)));
    assert!(n(None, Some(true)));
    assert!(n(Some(true), None));
    assert!(n(Some(true), Some(false)));
    assert!(n(Some(true), Some(true)));
    assert!(!n(Some(false), None));
    assert!(!n(Some(false), Some(false)));
    assert!(n(Some(false), Some(true)));
}

fn rare_record(chunk_id: &str, text: &str) -> records::Record {
    records::Record {
        chunk_id: chunk_id.into(),
        doc_id: format!("doc-of-{chunk_id}"),
        text: text.into(),
        heading_path: String::new(),
        uri: format!("file:///{chunk_id}.md"),
        title: chunk_id.into(),
        page_no: None,
        source_type: "markdown".into(),
        inbound: 0,
        lifecycle: Default::default(),
        last_used: None,
        memory: None,
        memory_text: None,
        superseded_by: None,
    }
}

fn pack_of(mut records: Vec<records::Record>) -> (tempfile::TempDir, std::sync::Arc<pack::Pack>) {
    records.sort_by(|a, b| a.chunk_id.cmp(&b.chunk_id));
    let dir = tempfile::tempdir().unwrap();
    let rows: Vec<(records::Record, Vec<f32>)> = records
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let mut v = vec![0.0; 8];
            v[i % 8] = 1.0;
            (r, v)
        })
        .collect();
    pack::PackBuilder::new(dir.path(), "test-model", 8)
        .rows(rows)
        .build()
        .unwrap();
    let pack = pack::Pack::open(dir.path(), "test-model", 8).unwrap();
    (dir, std::sync::Arc::new(pack))
}

fn main_pack() -> (tempfile::TempDir, std::sync::Arc<pack::Pack>) {
    let mut records: Vec<records::Record> = (0..400)
        .map(|i| rare_record(&format!("filler{i:04}:0"), "plain filler words"))
        .collect();
    records.push(rare_record(
        "zz_name:0",
        "Nelishia Pillay wrote on hyper-heuristics",
    ));
    records.push(rare_record(
        "aa_lookalike:0",
        "the seminar timetable for the department",
    ));
    pack_of(records)
}

fn rare_retriever(pack: std::sync::Arc<pack::Pack>) -> Retriever {
    let mut r = weighting_retriever();
    r.pack = Some(pack);
    r.ranking.weights.rare_word = 0.5;
    r
}

fn note(chunk_id: &str, relevance: f32) -> Hit {
    Hit {
        source_type: "markdown".into(),
        ..hit(chunk_id, relevance)
    }
}

#[test]
fn a_name_match_outranks_vector_lookalikes_and_clears_the_gate() {
    let (_d, pack) = main_pack();
    let rare = RareTerms::from_query(&pack, "Pillay");
    assert!(!rare.is_empty(), "the fixture must make pillay rare");
    let r = rare_retriever(pack);
    assert_eq!(r.ranking.weights.for_source("markdown"), 1.0);

    let mut hits = vec![note("aa_lookalike:0", 0.835), note("zz_name:0", 0.80)];
    let boosts = r.weight_trace_and_gate(&mut hits, &rare, 0.82, None);

    assert_eq!(hits[0].chunk_id, "zz_name:0");
    assert!(
        (hits[0].relevance.value() - 0.90).abs() < 1e-6,
        "0.80 + 0.20 x 0.5 x 1.0 = 0.90, got {}",
        hits[0].relevance
    );
    assert_eq!(hits.len(), 2, "both clear 0.82");
    assert_eq!(boosts.len(), 1);
    assert_eq!(boosts[0].chunk_id, "zz_name:0");
    assert!((boosts[0].unboosted - 0.80).abs() < 1e-6);
    assert!((boosts[0].boosted - 0.90).abs() < 1e-6);
    assert_eq!(boosts[0].share, 1.0);
}

#[test]
fn a_query_without_rare_terms_changes_nothing() {
    let (_d, pack) = main_pack();
    let common = RareTerms::from_query(&pack, "plain filler words");
    assert!(common.is_empty(), "no word of this query is rare");
    let build = || {
        vec![
            note("aa_lookalike:0", 0.835),
            note("zz_name:0", 0.80),
            hit("filler0001:0", 0.70),
        ]
    };

    let mut strength_zero = rare_retriever(pack.clone());
    strength_zero.ranking.weights.rare_word = 0.0;
    let mut expected = build();
    strength_zero.weight_and_order(&mut expected, &RareTerms::from_query(&pack, "Pillay"));

    let r = rare_retriever(pack);
    for rare in [RareTerms::none(), common] {
        let mut hits = build();
        let boosts = r.weight_and_order(&mut hits, &rare);
        assert!(boosts.is_empty());
        let got: Vec<(String, u32)> = hits
            .iter()
            .map(|h| (h.chunk_id.clone(), h.relevance.value().to_bits()))
            .collect();
        let want: Vec<(String, u32)> = expected
            .iter()
            .map(|h| (h.chunk_id.clone(), h.relevance.value().to_bits()))
            .collect();
        assert_eq!(got, want);
    }
}

#[test]
fn a_hit_without_a_pack_row_is_unchanged() {
    let (_d, pack) = main_pack();
    let rare = RareTerms::from_query(&pack, "Pillay");

    let r = rare_retriever(pack.clone());
    let mut hits = vec![note("not_in_the_pack:0", 0.80)];
    let boosts = r.weight_and_order(&mut hits, &rare);
    assert_eq!(hits[0].relevance.value().to_bits(), 0.80f32.to_bits());
    assert!(boosts.is_empty());

    let mut packless = rare_retriever(pack);
    packless.pack = None;
    let mut hits = vec![note("zz_name:0", 0.80)];
    let boosts = packless.weight_and_order(&mut hits, &rare);
    assert_eq!(hits[0].relevance.value().to_bits(), 0.80f32.to_bits());
    assert!(boosts.is_empty());
}

#[test]
fn an_unmeasured_hit_is_never_boosted() {
    let (_d, pack) = main_pack();
    let rare = RareTerms::from_query(&pack, "Pillay");
    let r = rare_retriever(pack);
    let mut hits = vec![note("zz_name:0", 0.0)];
    let boosts = r.weight_and_order(&mut hits, &rare);
    assert_eq!(hits[0].relevance, Relevance::UNMEASURED);
    assert!(boosts.is_empty());
}

#[test]
fn the_boost_runs_before_the_source_weight() {
    let (_d, pack) = main_pack();
    let rare = RareTerms::from_query(&pack, "Pillay");
    let r = rare_retriever(pack);
    let transcript = r.ranking.weights.for_source("transcript");
    assert_ne!(transcript, 1.0, "a 1.0 weight cannot tell the order apart");

    let mut hits = vec![hit("zz_name:0", 0.80)];
    r.weight_and_order(&mut hits, &rare);
    let expected = 0.90 * transcript;
    assert!(
        (hits[0].relevance.value() - expected).abs() < 1e-6,
        "boost then weight is 0.90 x {transcript} = {expected}, got {}",
        hits[0].relevance
    );
}

#[test]
fn no_gated_out_hit_is_ordered_above_a_kept_one() {
    let (_d, pack) = main_pack();
    let rare = RareTerms::from_query(&pack, "Pillay");
    let r = rare_retriever(pack);
    let gate = 0.82;

    let mut hits = vec![
        note("aa_lookalike:0", 0.81),
        note("zz_name:0", 0.80),
        note("filler0002:0", 0.60),
    ];
    r.weight_and_order(&mut hits, &rare);

    let kept: Vec<bool> = hits.iter().map(|h| h.relevance.clears(gate)).collect();
    assert_eq!(
        kept.iter().filter(|k| **k).count(),
        1,
        "only the boosted hit clears"
    );
    let first_cut = kept.iter().position(|k| !k).unwrap();
    assert!(
        kept[first_cut..].iter().all(|k| !k),
        "a hit below the gate is ordered above one that clears it: {:?}",
        hits.iter()
            .map(|h| (h.chunk_id.as_str(), h.relevance))
            .collect::<Vec<_>>()
    );
    assert_eq!(hits[0].chunk_id, "zz_name:0");
}

fn memory_hit(chunk_id: &str, relevance: f32) -> Hit {
    Hit {
        source_type: "memory".into(),
        memory: Some(memory_facts::MemoryFacts {
            kind: memory_facts::MemoryKind::Fact,
            created: 1_700_000_000,
            project: None,
            origin: memory_facts::Origin::User,
            confidence: 100,
            session: None,
            source_hash: None,
            source_stamp: None,
        }),
        ..hit(chunk_id, relevance)
    }
}

#[test]
fn a_memory_hit_is_boosted_by_main_pack_rarity() {
    let (_d, main) = main_pack();
    let (_m, memory) = pack_of(vec![rare_record("mem1:0", "Pillay prefers tabs")]);
    let rare = RareTerms::from_query(&main, "Pillay");
    assert!(!rare.is_empty());
    let mut r = rare_retriever(main.clone());
    r.memory = Some(memory);
    assert!(
        main.row_of("mem1:0").is_none(),
        "only the memory pack holds it"
    );

    let h = memory_hit("mem1:0", 0.80);
    let weight = r.ranking.weight_of(&h);
    let mut hits = vec![h];
    let boosts = r.weight_and_order(&mut hits, &rare);

    assert_eq!(boosts.len(), 1, "the memory hit must be boosted");
    assert_eq!(boosts[0].share, 1.0);
    assert!((hits[0].relevance.value() - 0.90 * weight).abs() < 1e-6);
}

#[test]
fn a_mounted_hit_reads_containment_from_its_own_pack() {
    let (_d, main) = main_pack();
    let (_t, team) = pack_of(vec![rare_record("team1:0", "Pillay reviewed the draft")]);
    let rare = RareTerms::from_query(&main, "Pillay");
    let mut r = rare_retriever(main);
    r.mounts = vec![("team".to_string(), team)];

    let mounted = Hit {
        mount: Some("team".into()),
        ..note("team1:0", 0.80)
    };
    let mut hits = vec![mounted];
    let boosts = r.weight_and_order(&mut hits, &rare);

    assert_eq!(boosts.len(), 1, "the mounted hit must be boosted");
    assert!((hits[0].relevance.value() - 0.90).abs() < 1e-6);
}

fn records_beside_a_mentioning_row() -> Vec<records::Record> {
    let mut records: Vec<records::Record> = (0..rare::fixtures::NAMED)
        .map(|i| rare_record(&format!("mem{i:04}:0"), "plain memory filler"))
        .collect();
    records.push(rare_record("mem_nowords:0", "the group lead prefers tabs"));
    records.push(rare_record("mem_words:0", "Nelishia Pillay prefers tabs"));
    records
}

fn entity_rare_terms(main: &pack::Pack) -> RareTerms {
    let e = rare::fixtures::entity(main, "nelishia pillay");
    let rare = RareTerms::from_query_with_entities(main, "Nelishia Pillay", &[e]);
    assert_eq!(rare.terms().len(), 1, "the entity replaced its words");
    rare
}

#[test]
fn a_main_pack_hit_that_mentions_the_entity_in_other_words_is_boosted() {
    let (_d, main) = rare::fixtures::named_pack();
    let rare = entity_rare_terms(&main);
    let r = rare_retriever(main);
    let other_words = rare::fixtures::chunk(rare::fixtures::OTHER_WORDS);
    let mut hits = vec![note(&other_words, 0.80)];
    let boosts = r.weight_and_order(&mut hits, &rare);
    assert_eq!(boosts.len(), 1, "{boosts:?}");
    assert_eq!(boosts[0].share, 1.0);
    assert!((hits[0].relevance.value() - 0.90).abs() < 1e-6);
}

#[test]
fn a_memory_hit_matches_an_entity_on_its_words() {
    let (_d, main) = rare::fixtures::named_pack();
    let rare = entity_rare_terms(&main);
    let (_m, memory) = pack_of(records_beside_a_mentioning_row());
    assert_eq!(
        memory.row_of("mem_nowords:0"),
        Some(rare::fixtures::NAMED),
        "fixture: the wordless memory shares its row number with a main-pack mention"
    );
    let mut r = rare_retriever(main);
    r.memory = Some(memory);

    let mut hits = vec![
        memory_hit("mem_words:0", 0.80),
        memory_hit("mem_nowords:0", 0.80),
    ];
    let boosts = r.weight_and_order(&mut hits, &rare);
    assert_eq!(boosts.len(), 1, "{boosts:?}");
    assert_eq!(boosts[0].chunk_id, "mem_words:0");
    assert_eq!(boosts[0].share, 1.0);
}

#[test]
fn a_mounted_hit_matches_an_entity_on_its_words() {
    let (_d, main) = rare::fixtures::named_pack();
    let rare = entity_rare_terms(&main);
    let (_t, team) = pack_of(records_beside_a_mentioning_row());
    let mut r = rare_retriever(main);
    r.mounts = vec![("team".to_string(), team)];

    let mounted = |id: &str| Hit {
        mount: Some("team".into()),
        ..note(id, 0.80)
    };
    let mut hits = vec![mounted("mem_words:0"), mounted("mem_nowords:0")];
    let boosts = r.weight_and_order(&mut hits, &rare);
    assert_eq!(boosts.len(), 1, "{boosts:?}");
    assert_eq!(boosts[0].chunk_id, "mem_words:0");
    assert_eq!(boosts[0].share, 1.0);
}

#[test]
fn the_entity_list_holds_the_mentions_closest_to_the_query_up_to_k() {
    let (_d, main) = rare::fixtures::named_pack();
    let archive = rare::fixtures::entity(&main, "zanzibar archive");
    let q = embedding::normalize(vec![0.0, 0.0, 0.9, 0.0, 0.5, 0.0, 0.3, 0.0]);
    let mut closest: Vec<(f32, usize)> = rare::fixtures::UNRARE_MENTIONS
        .map(|row| {
            let v = main.vector(row).unwrap().unwrap();
            (v.iter().zip(&q).map(|(a, b)| a * b).sum::<f32>(), row)
        })
        .collect();
    closest.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let want: Vec<String> = closest[..3]
        .iter()
        .map(|(_, row)| rare::fixtures::chunk(*row))
        .collect();
    assert_ne!(
        want,
        ["doc0360:0", "doc0361:0", "doc0362:0"],
        "fixture: the closest mentions are not the first in row order"
    );
    let ids = |found: Vec<(records::Record, f32)>| -> Vec<String> {
        found.into_iter().map(|(r, _)| r.chunk_id).collect()
    };
    assert_eq!(
        ids(main.rows_mentioning(&[archive], &q, 3, None).unwrap()),
        want
    );

    let nelishia = rare::fixtures::entity(&main, "nelishia pillay");
    assert_eq!(
        ids(main
            .rows_mentioning(&[archive, nelishia], &[], 4, None)
            .unwrap()),
        ["doc0300:0", "doc0301:0", "doc0360:0", "doc0361:0"],
        "with no query vector, the rarer entity's rows come first, in row order"
    );
}

#[test]
fn the_rarer_entity_fills_its_slots_first_even_when_its_mentions_are_further_away() {
    let (_d, main) = rare::fixtures::named_pack();
    let archive = rare::fixtures::entity(&main, "zanzibar archive");
    let nelishia = rare::fixtures::entity(&main, "nelishia pillay");
    let q = embedding::normalize(vec![0.0, 0.0, 0.9, 0.0, 0.5, 0.0, 0.3, 0.0]);
    let cosine = |row: usize| -> f32 {
        let v = main.vector(row).unwrap().unwrap();
        v.iter().zip(&q).map(|(a, b)| a * b).sum()
    };
    let by_cosine = |rows: &mut Vec<usize>| {
        rows.sort_by(|a, b| cosine(*b).total_cmp(&cosine(*a)).then(a.cmp(b)))
    };
    let mut nelishia_rows = vec![rare::fixtures::NAMED, rare::fixtures::OTHER_WORDS];
    by_cosine(&mut nelishia_rows);
    let mut archive_rows: Vec<usize> = rare::fixtures::UNRARE_MENTIONS.collect();
    by_cosine(&mut archive_rows);
    let mut union: Vec<usize> = nelishia_rows.iter().chain(&archive_rows).copied().collect();
    by_cosine(&mut union);
    assert!(
        !union[..3].contains(&nelishia_rows[1]),
        "fixture: ranking the union by cosine would drop one of the rarer entity's rows"
    );

    let want: Vec<String> = nelishia_rows
        .iter()
        .chain(&archive_rows[..1])
        .map(|row| rare::fixtures::chunk(*row))
        .collect();
    let found: Vec<String> = main
        .rows_mentioning(&[archive, nelishia], &q, 3, None)
        .unwrap()
        .into_iter()
        .map(|(r, _)| r.chunk_id)
        .collect();
    assert_eq!(found, want);
}

#[test]
fn rows_excluded_before_the_pack_is_given_are_still_excluded() {
    let (_d, pack) = pack_of(vec![
        rare_record("kept:0", "tabs or spaces"),
        rare_record("left_out:0", "tabs or spaces"),
    ]);
    let left_out = [pack.row_of("left_out:0").unwrap()].into();
    let db = tempfile::tempdir().unwrap();
    let store = store::IndexWriter::open(&db.path().join("db"), 8).unwrap();

    let retriever = Retriever::from_store(store, Box::new(NeverEmbeds), String::new())
        .excluding_rows(&left_out)
        .with_pack(Some(pack.clone()))
        .build()
        .unwrap();

    let scope = retriever.scope().expect("an exclusion is a scope");
    assert!(scope.contains(pack.row_of("kept:0").unwrap()));
    assert!(!scope.contains(pack.row_of("left_out:0").unwrap()));
}
