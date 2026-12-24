use crate::common;
use rhebok::shared::domain::model::{Chunk, Document, SourceType};

#[test]
fn expansion_pulls_adjacent_chunks_replacing_text_overlap() {
    let (_d, idx, _calls) = common::setup();
    let body = format!(
        "# T\n\n{}\n\n## Second\n\n{}",
        "alpha ".repeat(400),
        "beta ".repeat(400)
    );
    let doc = Document::new(SourceType::Markdown, "file:///a.md", "T", &body);
    idx.index_documents(std::slice::from_ref(&doc)).unwrap();

    let seed = rhebok::shared::domain::model::Chunk::id(&doc.id, 0);
    let expanded = idx
        .store()
        .expand(std::slice::from_ref(&seed), 1, 5)
        .unwrap();

    assert!(expanded
        .iter()
        .any(|h| h.chunk_id == rhebok::shared::domain::model::Chunk::id(&doc.id, 1)));
    assert!(
        !expanded.iter().any(|h| h.chunk_id == seed),
        "seeds are not re-returned"
    );
}

#[test]
fn expansion_follows_wikilinks_to_other_documents() {
    let (_d, idx, _calls) = common::setup();
    let mut a = Document::new(SourceType::Markdown, "file:///a.md", "A", "See [[b]].");
    a.links = vec!["b".into()];
    let b = Document::new(
        SourceType::Markdown,
        "file:///b.md",
        "b",
        "The answer is 42.",
    );
    idx.index_documents(&[a.clone(), b.clone()]).unwrap();
    idx.resolve_links(&[a.clone(), b.clone()]).unwrap();

    let expanded = idx
        .store()
        .expand(&[rhebok::shared::domain::model::Chunk::id(&a.id, 0)], 1, 5)
        .unwrap();
    assert!(
        expanded.iter().any(|h| h.doc_id == b.id),
        "linked note must be reachable"
    );
}

#[test]
fn adjacent_neighbours_are_ordered_numerically_not_lexicographically() {
    // chunk_id is "{doc_id}:{ord}", so ORDER BY c.id string-sorts the ordinal:
    // "…:10" lands before "…:8" because '1' < '8'. RRF derives rank from list
    // position, so that silently promotes a distant chunk over an adjacent one.
    let (_d, idx, _c) = common::setup();
    let mut body = String::from("# Doc\n\n");
    for i in 0..12 {
        body.push_str(&format!(
            "## Section {i}\n\n{}\n\n",
            "filler words here. ".repeat(90)
        ));
    }
    let doc = Document::new(SourceType::Markdown, "file:///big.md", "Big", &body);
    idx.index_documents(std::slice::from_ref(&doc)).unwrap();

    let hits = idx.store().expand(&[Chunk::id(&doc.id, 9)], 1, 8).unwrap();
    let ords: Vec<i64> = hits
        .iter()
        .filter_map(|h| h.chunk_id.rsplit(':').next()?.parse().ok())
        .collect();
    let mut sorted = ords.clone();
    sorted.sort_unstable();
    assert_eq!(
        ords, sorted,
        "neighbour ordinals must be numerically ordered, got {ords:?}"
    );
}

#[test]
fn linked_neighbours_are_not_crowded_out_by_adjacent_ones() {
    // Each traversal has its own LIMIT. Concatenating then truncating meant a
    // long document's adjacent chunks could consume the whole budget and drop
    // every wikilinked note.
    let (_d, idx, _c) = common::setup();
    let mut body = String::from("# Long\n\n");
    for i in 0..10 {
        body.push_str(&format!(
            "## S{i}\n\n{}\n\n",
            "filler words here. ".repeat(90)
        ));
    }
    body.push_str("See [[target]].");
    let mut long = Document::new(SourceType::Markdown, "file:///long.md", "Long", &body);
    long.links = vec!["target".into()];
    let target = Document::new(
        SourceType::Markdown,
        "file:///target.md",
        "target",
        "# Target\n\nThe answer.",
    );

    let docs = vec![long.clone(), target.clone()];
    idx.index_documents(&docs).unwrap();
    idx.resolve_links(&docs).unwrap();

    let hits = idx.store().expand(&[Chunk::id(&long.id, 4)], 1, 2).unwrap();
    assert!(
        hits.iter().any(|h| h.doc_id == target.id),
        "a linked document must survive a budget that adjacency alone could fill"
    );
}

#[test]
fn expansion_respects_max_neighbors() {
    let (_d, idx, _calls) = common::setup();
    let body = format!("# T\n\n{}", "word ".repeat(4000));
    let doc = Document::new(SourceType::Markdown, "file:///a.md", "T", &body);
    idx.index_documents(std::slice::from_ref(&doc)).unwrap();
    let seed = rhebok::shared::domain::model::Chunk::id(&doc.id, 0);
    assert!(idx.store().expand(&[seed], 2, 2).unwrap().len() <= 2);
}

#[test]
fn expansion_of_nothing_is_empty_not_an_error() {
    let (_d, idx, _calls) = common::setup();
    assert!(idx.store().expand(&[], 1, 5).unwrap().is_empty());
}

/// Expansion follows the links a human wrote, not the lifecycle pointers the
/// indexer materialises.
///
/// `expand` has a `LIMIT max_neighbors`. A `superseded-by` edge that consumes
/// one of those slots displaces a neighbour worth reading — and it points at a
/// record the vault has explicitly retired.
///
/// Distinct from the demotion in `LifecycleSource`, which stops such a hit
/// being injected undemoted once it is in the pool. This stops it entering the
/// pool at all. Both are wanted: a superseded document reached by an ordinary
/// wikilink should still be expanded to, and still demoted.
#[test]
fn expansion_follows_wikilinks_and_not_lifecycle_edges() {
    let (_d, idx, _calls) = common::setup();

    let live = Document::new(
        SourceType::Markdown,
        "file:///new.md",
        "Maven",
        "The current decision.",
    );
    let dead = Document::new(
        SourceType::Markdown,
        "file:///old.md",
        "Ant",
        "The retired decision.",
    );
    let cited = Document::new(
        SourceType::Markdown,
        "file:///tooling.md",
        "Tooling",
        "A note the live record links to.",
    );
    idx.index_documents(&[live.clone(), dead.clone(), cited.clone()])
        .unwrap();

    // The live record links to `tooling` in prose AND declares that it
    // supersedes `old`. Expansion must reach the first and not the second.
    idx.store()
        .link_documents(&live.id, &cited.id, "wikilink")
        .unwrap();
    idx.store()
        .link_documents(&live.id, &dead.id, "supersedes")
        .unwrap();

    let seed = rhebok::shared::domain::model::Chunk::id(&live.id, 0);
    let expanded = idx
        .store()
        .expand(std::slice::from_ref(&seed), 1, 10)
        .unwrap();
    let reached: std::collections::HashSet<String> =
        expanded.iter().map(|h| h.doc_id.clone()).collect();

    assert!(
        reached.contains(&cited.id),
        "the prose wikilink must still be followed; reached {reached:?}"
    );
    assert!(
        !reached.contains(&dead.id),
        "a `supersedes` edge is a tombstone pointer, not a link a reader would \
         click — following it spends a neighbour slot on a retired record; \
         reached {reached:?}"
    );

    // And the OTHER direction, which is not symmetric with it. Seeding from the
    // RETIRED record must still reach its replacement: `superseded-by` sits on
    // the dead document and points at the live one, and landing on a dead
    // decision and being shown the current one is the whole point.
    //
    // The first cut of this filter admitted `wikilink` alone, which passed the
    // two assertions above while quietly removing this traversal. An ADR may
    // declare `superseded-by:` in frontmatter without also writing the prose
    // link, and for those the replacement becomes unreachable — `LifecycleSource`
    // cannot compensate, because it demotes what is in the pool and an
    // unreachable document is absent rather than demoted.
    idx.store()
        .link_documents(&dead.id, &live.id, "superseded-by")
        .unwrap();
    let from_dead = rhebok::shared::domain::model::Chunk::id(&dead.id, 0);
    let reached_from_dead: std::collections::HashSet<String> = idx
        .store()
        .expand(std::slice::from_ref(&from_dead), 1, 10)
        .unwrap()
        .iter()
        .map(|h| h.doc_id.clone())
        .collect();
    assert!(
        reached_from_dead.contains(&live.id),
        "`superseded-by` points from the retired record AT its replacement — \
         dropping it makes the live record unreachable from the dead one; \
         reached {reached_from_dead:?}"
    );
}

const EXPAND_PROBE_STORE: &str = "RHEBOK_EXPAND_PROBE_STORE";
const BULKY_DOCUMENTS: usize = 64;
const BULKY_CHUNKS_PER_DOCUMENT: usize = 8;
const BULKY_CHUNK_BYTES: usize = 128 * 1024;
const BULKY_TEXT_BYTES: u64 =
    (BULKY_DOCUMENTS * BULKY_CHUNKS_PER_DOCUMENT * BULKY_CHUNK_BYTES) as u64;

fn expand_probe_seed() -> String {
    Chunk::id(&Document::new_id("file:///seed.md"), 0)
}

fn write_a_seed_beside_unrelated_documents(
    idx: &rhebok::contexts::corpus::Indexer,
    chunk_bytes: usize,
) {
    let mut seed = Document::new(
        SourceType::Markdown,
        "file:///seed.md",
        "Seed",
        &format!(
            "# Seed\n\n{}\n\n## Second\n\n{}\n\nSee [[target]].",
            "alpha ".repeat(400),
            "beta ".repeat(400)
        ),
    );
    seed.links = vec!["target".into()];
    let target = Document::new(
        SourceType::Markdown,
        "file:///target.md",
        "target",
        "The answer is 42.",
    );
    idx.index_documents(&[seed.clone(), target.clone()])
        .unwrap();
    idx.resolve_links(&[seed, target]).unwrap();

    idx.store()
        .in_transaction(|store| {
            for d in 0..BULKY_DOCUMENTS {
                let doc = Document::new(
                    SourceType::Markdown,
                    &format!("file:///bulky-{d}.md"),
                    &format!("Bulky {d}"),
                    "",
                );
                store.upsert_document(&doc)?;
                let chunks: Vec<Chunk> = (0..BULKY_CHUNKS_PER_DOCUMENT as i64)
                    .map(|ord| Chunk {
                        id: Chunk::id(&doc.id, ord),
                        doc_id: doc.id.clone(),
                        ord,
                        text: "x".repeat(chunk_bytes),
                        embed_text: format!("bulky {d} {ord}"),
                        heading_path: String::new(),
                        page_no: None,
                    })
                    .collect();
                let vecs = vec![vec![0.5_f32; 4]; chunks.len()];
                store.replace_chunks(&doc.id, &chunks, &vecs)?;
            }
            Ok(())
        })
        .unwrap();
}

fn peak_growth_of_one_expansion(chunk_bytes: usize) -> u64 {
    let (dir, idx, _calls) = common::setup();
    write_a_seed_beside_unrelated_documents(&idx, chunk_bytes);
    drop(idx);

    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "retrieve_graph::expand_footprint_probe",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(EXPAND_PROBE_STORE, dir.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "the probe failed: {stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
        .lines()
        .find_map(|l| l.split_once("expand peak growth: ").map(|(_, v)| v))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or_else(|| panic!("the probe printed no measurement: {stdout}"))
}

#[test]
fn graph_expansion_does_not_read_the_text_of_chunks_it_does_not_return() {
    let small = peak_growth_of_one_expansion(16);
    let bulky = peak_growth_of_one_expansion(BULKY_CHUNK_BYTES);
    let grown_by_text = bulky.saturating_sub(small);
    assert!(
        grown_by_text < BULKY_TEXT_BYTES / 4,
        "one expansion peaked {grown_by_text} bytes higher when documents the seed never reaches \
         held {BULKY_TEXT_BYTES} bytes of chunk text ({small} bytes with tiny chunks, {bulky} with \
         bulky ones)"
    );
}

#[test]
#[ignore = "child process of graph_expansion_does_not_read_the_text_of_chunks_it_does_not_return"]
fn expand_footprint_probe() {
    let Some(dir) = std::env::var_os(EXPAND_PROBE_STORE) else {
        return;
    };
    let store =
        rhebok::shared::infrastructure::store::IndexReader::open(std::path::Path::new(&dir), 4)
            .unwrap();
    let before = rhebok::contexts::evaluation::synthetic::peak_rss_bytes();
    let hits = store.expand(&[expand_probe_seed()], 2, 12).unwrap();
    let grown = rhebok::contexts::evaluation::synthetic::peak_rss_bytes().saturating_sub(before);
    let reached: std::collections::HashSet<String> = hits.iter().map(|h| h.uri.clone()).collect();
    assert!(
        reached.contains("file:///target.md") && !reached.iter().any(|u| u.contains("bulky")),
        "the probe must reach the seed's own neighbours and nothing else; reached {reached:?}"
    );
    println!("expand peak growth: {grown}");
}

fn row_chunk(doc: usize, ord: usize) -> String {
    format!("doc{doc:03}:{ord}")
}

fn row(doc: usize, ord: usize) -> u32 {
    (doc * 2 + ord) as u32
}

fn entity_graph_source(
    docs: usize,
    links: &[(usize, usize)],
    mentions: &[(usize, usize, &str)],
) -> (
    Vec<String>,
    rhebok::shared::infrastructure::pack::graph::Source,
) {
    let ids: Vec<String> = (0..docs)
        .flat_map(|d| [row_chunk(d, 0), row_chunk(d, 1)])
        .collect();
    let documents: Vec<String> = (0..docs).map(|d| format!("doc{d:03}")).collect();
    let source = rhebok::shared::infrastructure::pack::graph::Source {
        chunks: (0..docs)
            .flat_map(|d| (0..2).map(move |o| (row_chunk(d, o), format!("doc{d:03}"), o as i64)))
            .collect(),
        documents: documents.clone(),
        next_chunk: (0..docs)
            .map(|d| (row_chunk(d, 0), row_chunk(d, 1)))
            .collect(),
        links: links
            .iter()
            .map(|(from, to)| {
                (
                    format!("doc{from:03}"),
                    format!("doc{to:03}"),
                    "wikilink".to_string(),
                )
            })
            .collect(),
        mentions: mentions
            .iter()
            .map(|(d, o, name)| (row_chunk(*d, *o), name.to_string(), "person".to_string()))
            .collect(),
        eligible_documents: documents,
    };
    (ids, source)
}

fn entity_graph(
    docs: usize,
    links: &[(usize, usize)],
    mentions: &[(usize, usize, &str)],
) -> (
    tempfile::TempDir,
    rhebok::shared::infrastructure::pack::graph::Reader,
) {
    let dir = tempfile::tempdir().unwrap();
    let (ids, source) = entity_graph_source(docs, links, mentions);
    rhebok::shared::infrastructure::pack::graph::write(dir.path(), &ids, &source).unwrap();
    let reader = rhebok::shared::infrastructure::pack::graph::Reader::open(dir.path(), ids.len())
        .unwrap()
        .unwrap();
    (dir, reader)
}

#[test]
fn the_rarer_entity_is_followed_first() {
    let (_dir, graph) = entity_graph(
        40,
        &[],
        &[
            (0, 0, "Aaron Common"),
            (1, 0, "Aaron Common"),
            (1, 1, "Aaron Common"),
            (0, 0, "Zed Rare"),
            (2, 0, "Zed Rare"),
        ],
    );
    assert_eq!(
        graph.expand(&[row(0, 0)], 1, 3, true).unwrap(),
        vec![row(0, 1), row(2, 0), row(1, 0)],
        "Zed Rare has 2 rows and Aaron Common 3, so Zed Rare's row comes first \
         although Aaron Common has the lower ordinal and both span 2 documents"
    );

    let (_tied, tied) = entity_graph(
        40,
        &[],
        &[
            (0, 0, "Bob Tie"),
            (4, 0, "Bob Tie"),
            (0, 0, "Yan Tie"),
            (3, 0, "Yan Tie"),
        ],
    );
    assert_eq!(
        tied.expand(&[row(0, 0)], 1, 3, true).unwrap(),
        vec![row(0, 1), row(4, 0), row(3, 0)],
        "equal row counts fall back to the entity ordinal, not the row number"
    );
}

#[test]
fn the_cap_holds_across_three_arms() {
    let (_dir, graph) = entity_graph(
        100,
        &[(0, 5), (0, 6), (0, 7)],
        &[
            (0, 0, "Graham Kendall"),
            (10, 0, "Graham Kendall"),
            (11, 0, "Graham Kendall"),
            (12, 1, "Graham Kendall"),
        ],
    );
    let every_arm = [
        row(0, 1),
        row(5, 0),
        row(10, 0),
        row(6, 0),
        row(11, 0),
        row(7, 0),
        row(12, 1),
    ];
    for max in 0..=10 {
        let got = graph.expand(&[row(0, 0)], 1, max, true).unwrap();
        assert_eq!(
            got,
            every_arm[..max.min(every_arm.len())],
            "adjacent, linked and entity rows take turns, and {max} caps all three together"
        );
    }
}

#[test]
fn a_rare_entity_row_the_linked_arm_will_not_offer_still_comes_back() {
    let links = [(0, 5), (0, 6), (0, 7), (0, 8)];
    let (_past, past_the_cap) =
        entity_graph(40, &links, &[(0, 0, "Rare Person"), (8, 0, "Rare Person")]);
    assert_eq!(
        past_the_cap.expand(&[row(0, 0)], 1, 3, true).unwrap(),
        vec![row(0, 1), row(5, 0), row(8, 0)],
        "doc 8 is the linked arm's fourth row, past a cap of 3, so only the entity arm can \
         offer it"
    );

    let (_inside, inside_the_cap) =
        entity_graph(40, &links, &[(0, 0, "Rare Person"), (7, 0, "Rare Person")]);
    assert_eq!(
        inside_the_cap.expand(&[row(0, 0)], 1, 3, true).unwrap(),
        vec![row(0, 1), row(5, 0), row(7, 0)],
        "doc 7 is the linked arm's third row, inside a cap of 3 but never reached by its \
         turns, so the entity arm must still offer it"
    );
}

#[test]
fn the_entity_arm_is_one_hop_whatever_hops_is() {
    let (_dir, graph) = entity_graph(
        40,
        &[],
        &[
            (0, 0, "Ada One"),
            (1, 0, "Ada One"),
            (1, 0, "Bea Two"),
            (2, 0, "Bea Two"),
        ],
    );
    for hops in [1u8, 2, 3] {
        let got = graph.expand(&[row(0, 0)], hops, 12, true).unwrap();
        assert!(
            got.contains(&row(1, 0)),
            "the seed's own entity must be followed at hops {hops}: {got:?}"
        );
        assert!(
            !got.contains(&row(2, 0)),
            "doc 2 shares an entity only with a row the entity arm reached, so reaching it \
             walks entities transitively at hops {hops}: {got:?}"
        );
    }
}

struct EntityCorpus {
    _dir: tempfile::TempDir,
    idx: rhebok::contexts::corpus::Indexer,
    pack_dir: tempfile::TempDir,
    a: Document,
    b: Document,
}

fn first_chunk_of(
    store: &rhebok::shared::infrastructure::store::IndexWriter,
    doc: &Document,
) -> String {
    store
        .all_rows_for_pack()
        .unwrap()
        .into_iter()
        .map(|(r, _)| r)
        .find(|r| r.doc_id == doc.id)
        .map(|r| r.chunk_id)
        .unwrap()
}

fn entity_corpus() -> EntityCorpus {
    let (dir, idx, _calls) = common::setup();
    let mut docs: Vec<Document> = (0..40)
        .map(|i| {
            Document::new(
                SourceType::Markdown,
                &format!("file:///notes/n{i}.md"),
                &format!("n{i}"),
                &format!("plain lowercase filler about topic {i} with nothing named in it"),
            )
        })
        .collect();
    let mut long_body = String::from("# Long\n\n");
    for i in 0..6 {
        long_body.push_str(&format!(
            "## S{i}\n\n{}\n\n",
            "filler words here. ".repeat(90)
        ));
    }
    let long = Document::new(SourceType::Markdown, "file:///long.md", "Long", &long_body);
    let a = Document::new(
        SourceType::Markdown,
        "file:///a.md",
        "a",
        "Graham Kendall reviewed the pooling design.",
    );
    let b = Document::new(
        SourceType::Markdown,
        "file:///b.md",
        "b",
        "Graham Kendall signed off the rollout.",
    );
    docs.extend([long.clone(), a.clone(), b.clone()]);
    idx.index_documents(&docs).unwrap();
    let store = idx.store();
    store
        .link_documents(&docs[0].id, &long.id, "wikilink")
        .unwrap();
    for doc in [&a, &b] {
        store
            .mention_entity(&first_chunk_of(store, doc), "Graham Kendall", "person")
            .unwrap();
    }
    let long_chunk = store
        .all_rows_for_pack()
        .unwrap()
        .into_iter()
        .map(|(r, _)| r)
        .find(|r| r.doc_id == long.id && r.chunk_id != Chunk::id(&long.id, 0))
        .unwrap()
        .chunk_id;
    for chunk in [first_chunk_of(store, &docs[3]), long_chunk] {
        store.mention_entity(&chunk, "Acme-42", "id").unwrap();
    }

    let pack_dir = tempfile::tempdir().unwrap();
    let rows = store.all_rows_for_pack().unwrap();
    let ids: Vec<String> = rows.iter().map(|(r, _)| r.chunk_id.clone()).collect();
    rhebok::shared::infrastructure::pack::PackBuilder::new(pack_dir.path(), "fake@4", 4)
        .rows(rows)
        .build()
        .unwrap();
    rhebok::shared::infrastructure::pack::graph::write(
        pack_dir.path(),
        &ids,
        &store.graph_for_pack().unwrap(),
    )
    .unwrap();
    EntityCorpus {
        _dir: dir,
        idx,
        pack_dir,
        a,
        b,
    }
}

fn pack_ids(
    pack: &rhebok::shared::infrastructure::pack::Pack,
    seeds: &[String],
    hops: u8,
    max: usize,
    follow: bool,
) -> Vec<String> {
    pack.expand(seeds, hops, max, follow)
        .unwrap()
        .into_iter()
        .map(|r| r.chunk_id)
        .collect()
}

#[test]
fn following_an_entity_reaches_a_chunk_in_another_document() {
    let c = entity_corpus();
    let pack =
        rhebok::shared::infrastructure::pack::Pack::open(c.pack_dir.path(), "fake@4", 4).unwrap();
    let seed = first_chunk_of(c.idx.store(), &c.a);
    let target = first_chunk_of(c.idx.store(), &c.b);

    let followed = pack_ids(&pack, std::slice::from_ref(&seed), 1, 5, true);
    assert!(
        followed.contains(&target),
        "a.md and b.md share only Graham Kendall, no wikilink; following it must reach b.md: \
         {followed:?}"
    );
    let unfollowed = pack_ids(&pack, std::slice::from_ref(&seed), 1, 5, false);
    assert!(
        !unfollowed.contains(&target),
        "with the switch off nothing reaches b.md: {unfollowed:?}"
    );
}

#[test]
fn link_off_expands_exactly_as_before() {
    let c = entity_corpus();
    let pack =
        rhebok::shared::infrastructure::pack::Pack::open(c.pack_dir.path(), "fake@4", 4).unwrap();
    let store = c.idx.store();
    let chunks: Vec<String> = store
        .all_rows_for_pack()
        .unwrap()
        .into_iter()
        .map(|(r, _)| r.chunk_id)
        .collect();
    let mut seed_sets: Vec<Vec<String>> = chunks.iter().map(|id| vec![id.clone()]).collect();
    for (i, a) in chunks.iter().enumerate() {
        seed_sets.push(vec![
            a.clone(),
            chunks[(i * 7 + 3) % chunks.len()].clone(),
            chunks[(i * 11 + 5) % chunks.len()].clone(),
        ]);
    }

    let mut entity_differs = 0;
    for seeds in &seed_sets {
        for (hops, max) in [(1u8, 5usize), (1, 8), (2, 12), (2, 2), (1, 1)] {
            let two_arm: Vec<String> = store
                .expand(seeds, hops, max)
                .unwrap()
                .into_iter()
                .map(|h| h.chunk_id)
                .collect();
            assert_eq!(
                pack_ids(&pack, seeds, hops, max, false),
                two_arm,
                "seeds {seeds:?}, hops {hops}, up to {max}"
            );
            entity_differs += usize::from(pack_ids(&pack, seeds, hops, max, true) != two_arm);
        }
    }
    assert!(
        entity_differs > 0,
        "the fixture must carry entities that change expansion when followed"
    );
}

struct FixedQuery;

impl rhebok::contexts::embedding::Embedder for FixedQuery {
    fn embed_documents(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        Ok(texts.iter().map(|_| vec![1.0, 0.0, 0.0, 0.0]).collect())
    }
    fn embed_query(&self, _text: &str) -> anyhow::Result<Vec<f32>> {
        Ok(vec![1.0, 0.0, 0.0, 0.0])
    }
    fn warm(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn model_id(&self) -> String {
        "fake@4".into()
    }
    fn dimensions(&self) -> usize {
        4
    }
}

fn ranking_record(chunk_id: &str) -> rhebok::shared::infrastructure::pack::records::Record {
    let (doc, _) = chunk_id.split_once(':').unwrap();
    rhebok::shared::infrastructure::pack::records::Record {
        chunk_id: chunk_id.to_string(),
        doc_id: doc.to_string(),
        text: format!("record body {chunk_id}"),
        heading_path: String::new(),
        uri: format!("file:///{doc}.md"),
        title: doc.to_string(),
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

fn unit(v: [f32; 4]) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.iter().map(|x| x / n).collect()
}

const SEED_DOC: usize = 0;
const HIGH_DOC: usize = 5;
const LINKED_DOC: usize = 59;

fn ranking_pack(dir: &std::path::Path) {
    let (ids, source) = entity_graph_source(
        60,
        &[],
        &[
            (SEED_DOC, 0, "Graham Kendall"),
            (LINKED_DOC, 0, "Graham Kendall"),
        ],
    );
    let rows: Vec<(
        rhebok::shared::infrastructure::pack::records::Record,
        Vec<f32>,
    )> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let vector = if *id == row_chunk(SEED_DOC, 0) {
                unit([1.0, 0.0, 0.0, 0.0])
            } else if *id == row_chunk(HIGH_DOC, 0) {
                unit([0.95, 0.312, 0.0, 0.0])
            } else if *id == row_chunk(LINKED_DOC, 0) {
                unit([-0.6, 0.0, 0.8, 0.0])
            } else {
                let c = 0.8 - i as f32 * 0.005;
                unit([c, (1.0 - c * c).sqrt(), 0.0, 0.0])
            };
            (ranking_record(id), vector)
        })
        .collect();
    rhebok::shared::infrastructure::pack::PackBuilder::new(dir, "fake@4", 4)
        .rows(rows)
        .build()
        .unwrap();
    rhebok::shared::infrastructure::pack::graph::write(dir, &ids, &source).unwrap();
}

#[test]
fn an_entity_linked_hit_is_ranked_by_relevance_like_any_graph_hit() {
    let dir = tempfile::tempdir().unwrap();
    ranking_pack(dir.path());
    let pack = std::sync::Arc::new(
        rhebok::shared::infrastructure::pack::Pack::open(dir.path(), "fake@4", 4).unwrap(),
    );
    let profile = rhebok::shared::domain::config::Profile::tier(4);
    let linked = row_chunk(LINKED_DOC, 0);
    let high = row_chunk(HIGH_DOC, 0);

    let search = |follow: bool| {
        rhebok::contexts::retrieval::Retriever::packed(
            pack.clone(),
            Box::new(FixedQuery),
            String::new(),
        )
        .with_entity_links(follow)
        .build()
        .unwrap()
        .search_explained("pooling rollout", &profile, 0.0, 1_000_000)
        .unwrap()
    };
    let graph_hits = |e: &rhebok::contexts::retrieval::Explain| -> Vec<String> {
        e.stages
            .iter()
            .find(|s| s.name == "graph")
            .expect("tier 4 runs the graph stage")
            .hits
            .iter()
            .map(|h| h.chunk_id.clone())
            .collect()
    };

    let off = search(false);
    assert!(
        !graph_hits(&off).contains(&linked) && !off.fused.iter().any(|h| h.chunk_id == linked),
        "the linked chunk has the lowest cosine in the pack, so without the entity arm \
         nothing reaches it"
    );

    let on = search(true);
    assert!(
        graph_hits(&on).contains(&linked),
        "the entity arm must reach the linked chunk: {:?}",
        graph_hits(&on)
    );
    let pool = &on
        .stages
        .iter()
        .find(|s| s.name == "fused")
        .expect("tier 4 records the weighted pool")
        .hits;
    let position = |id: &str| pool.iter().position(|h| h.chunk_id == id);
    let linked_at = position(&linked).expect("the linked chunk enters the pool");
    let high_at = position(&high).expect("the high-cosine chunk enters the pool");
    assert!(
        high_at < linked_at,
        "a graph hit with a low cosine must not outrank a high-cosine hit: {:?}",
        pool.iter()
            .map(|h| (&h.chunk_id, h.relevance))
            .collect::<Vec<_>>()
    );
    let relevance = pool[linked_at].relevance;
    assert!(
        (relevance - 0.2).abs() < 0.01,
        "the linked chunk carries its measured relevance, (1 + -0.6) / 2, not a graph score: \
         {relevance}"
    );
    let shown = |id: &str| on.fused.iter().position(|h| h.chunk_id == id);
    let high_shown = shown(&high).expect("the high-cosine chunk is in the results");
    assert!(
        shown(&linked).is_none_or(|at| at > high_shown),
        "the linked chunk must not be shown above the high-cosine chunk"
    );
}

#[test]
fn entity_links_are_followed_only_when_entities_and_link_are_both_on() {
    let dir = tempfile::tempdir().unwrap();
    ranking_pack(dir.path());
    let pack = std::sync::Arc::new(
        rhebok::shared::infrastructure::pack::Pack::open(dir.path(), "fake@4", 4).unwrap(),
    );
    let profile = rhebok::shared::domain::config::Profile::tier(4);
    let linked = row_chunk(LINKED_DOC, 0);

    let reaches_linked = |enabled: bool, link: bool| {
        let mut cfg = rhebok::shared::domain::config::Config::default();
        cfg.entities.enabled = enabled;
        cfg.entities.link = link;
        let retriever = rhebok::contexts::retrieval::configured_from_opened(
            &cfg,
            cfg.weights_for(rhebok::shared::domain::config::Surface::Hook),
            &profile,
            Box::new(FixedQuery),
            Some(pack.clone()),
            Ok(None),
        )
        .unwrap()
        .build()
        .unwrap();
        assert!(retriever.store().is_none());
        retriever
            .search_explained("pooling rollout", &profile, 0.0, 1_000_000)
            .unwrap()
            .stages
            .iter()
            .find(|s| s.name == "graph")
            .expect("tier 4 runs the graph stage")
            .hits
            .iter()
            .any(|h| h.chunk_id == linked)
    };

    assert!(
        reaches_linked(true, true),
        "entities and link on follow the entity"
    );
    assert!(!reaches_linked(true, false), "link off follows nothing");
    assert!(
        !reaches_linked(false, true),
        "link without entities is a warning in config check and does nothing"
    );
    assert!(!reaches_linked(false, false));
}
