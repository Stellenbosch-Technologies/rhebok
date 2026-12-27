use rhebok::contexts::retrieval::connected::Connected;
use rhebok::contexts::retrieval::{Retriever, RetrieverBuilder};
use rhebok::shared::domain::config::Profile;
use rhebok::shared::domain::hit::Hit;
use rhebok::shared::infrastructure::pack::{Pack, PackBuilder};
use std::sync::Arc;

const QUERY: [f32; 4] = [1.0, 0.0, 0.0, 0.0];
const FAR: usize = 59;

fn doc(n: usize) -> String {
    format!("doc{n:03}")
}

fn chunk(n: usize, ord: usize) -> String {
    format!("doc{n:03}:{ord}")
}

fn at_cosine(c: f32) -> Vec<f32> {
    vec![c, (1.0 - c * c).sqrt(), 0.0, 0.0]
}

fn record(n: usize, ord: usize) -> rhebok::shared::infrastructure::pack::records::Record {
    rhebok::shared::infrastructure::pack::records::Record {
        chunk_id: chunk(n, ord),
        doc_id: doc(n),
        text: format!("record body {n} {ord}"),
        heading_path: String::new(),
        uri: format!("file:///{}.md", doc(n)),
        title: format!("Title {n}"),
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

struct Linked {
    _dir: tempfile::TempDir,
    pack: Pack,
}

fn build(
    dir: &std::path::Path,
    rows: Vec<(
        rhebok::shared::infrastructure::pack::records::Record,
        Vec<f32>,
    )>,
) {
    PackBuilder::new(dir, "fake@4", 4)
        .rows(rows)
        .build()
        .unwrap();
}

fn rows_of(
    chunks: &[(usize, usize, f32)],
) -> Vec<(
    rhebok::shared::infrastructure::pack::records::Record,
    Vec<f32>,
)> {
    let mut rows: Vec<_> = chunks
        .iter()
        .map(|(n, ord, cosine)| (record(*n, *ord), at_cosine(*cosine)))
        .collect();
    rows.sort_by(|a, b| a.0.chunk_id.cmp(&b.0.chunk_id));
    rows
}

fn publish(chunks: &[(usize, usize, f32)], links: &[(usize, usize)]) -> Linked {
    let dir = tempfile::tempdir().unwrap();
    let rows = rows_of(chunks);
    let ids: Vec<String> = rows.iter().map(|(r, _)| r.chunk_id.clone()).collect();
    let documents: std::collections::BTreeSet<String> =
        chunks.iter().map(|(n, _, _)| doc(*n)).collect();
    let source = rhebok::shared::infrastructure::pack::graph::Source {
        chunks: chunks
            .iter()
            .map(|(n, ord, _)| (chunk(*n, *ord), doc(*n), *ord as i64))
            .collect(),
        documents: documents.into_iter().collect(),
        next_chunk: chunks
            .iter()
            .map(|(n, ord, _)| (chunk(*n, *ord), chunk(*n, *ord + 1)))
            .collect(),
        links: links
            .iter()
            .map(|(from, to)| (doc(*from), doc(*to), "wikilink".to_string()))
            .collect(),
        ..Default::default()
    };
    build(dir.path(), rows);
    rhebok::shared::infrastructure::pack::graph::write(dir.path(), &ids, &source).unwrap();
    let pack = Pack::open(dir.path(), "fake@4", 4).unwrap();
    Linked { _dir: dir, pack }
}

fn sixty_documents() -> Vec<(usize, usize, f32)> {
    (0..60)
        .flat_map(|n| [(n, 0), (n, 1)])
        .map(|(n, ord)| {
            let cosine = match (n, ord) {
                (0, 0) => 1.0,
                (FAR, 0) => -0.6,
                (FAR, 1) => 0.2,
                _ => 0.9 - (2 * n + ord) as f32 * 0.002,
            };
            (n, ord, cosine)
        })
        .collect()
}

fn linked(links: &[(usize, usize)]) -> Linked {
    publish(&sixty_documents(), links)
}

struct FixedQuery;

impl rhebok::contexts::embedding::Embedder for FixedQuery {
    fn embed_documents(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        Ok(texts.iter().map(|_| QUERY.to_vec()).collect())
    }
    fn embed_query(&self, _text: &str) -> anyhow::Result<Vec<f32>> {
        Ok(QUERY.to_vec())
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

fn configured(pack: Pack) -> RetrieverBuilder {
    Retriever::packed(pack, Box::new(FixedQuery), String::new())
}

fn asking(pack: Pack) -> Retriever {
    configured(pack).build().unwrap()
}

fn search(r: &Retriever) -> (Vec<Hit>, anyhow::Result<Vec<Connected>>) {
    let mut profile = Profile::tier(1);
    profile.budget_ms = 0;
    let (hits, report) = r
        .search_gated_with_report("pooling rollout", &profile, 0.0)
        .unwrap();
    let connected = r.connected_notes(&hits, &report);
    (hits, connected)
}

fn found(links: &[(usize, usize)]) -> Vec<(String, String)> {
    let (_, connected) = search(&asking(linked(links).pack));
    connected
        .unwrap()
        .into_iter()
        .map(|c| (c.hit.chunk_id, c.via_title))
        .collect()
}

fn far_through(seed: usize) -> Vec<(String, String)> {
    vec![(chunk(FAR, 1), format!("Title {seed}"))]
}

#[test]
fn a_linked_note_is_found_in_both_directions_with_its_best_chunk() {
    assert_eq!(found(&[(0, FAR)]), far_through(0));
    assert_eq!(found(&[(FAR, 0)]), far_through(0));
    assert_eq!(found(&[]), []);
}

#[test]
fn mutual_and_self_links_return_a_note_once_through_the_strongest_result() {
    assert_eq!(
        found(&[(1, FAR), (0, FAR), (FAR, 0), (0, 0), (FAR, FAR)]),
        far_through(0)
    );
}

#[test]
fn a_note_that_is_already_a_result_is_not_returned() {
    assert_eq!(found(&[(0, 1), (1, 2)]), []);
}

#[test]
fn at_most_three_come_back_most_relevant_first() {
    let got: Vec<String> = found(&[(0, 53), (0, 50), (0, 52), (0, 51)])
        .into_iter()
        .map(|(chunk, _)| chunk)
        .collect();
    assert_eq!(got, [chunk(50, 0), chunk(51, 0), chunk(52, 0)]);
}

#[test]
fn an_index_page_is_neither_returned_nor_followed() {
    let many_in = |count: usize| -> Vec<(usize, usize)> {
        (20..20 + count)
            .map(|from| (from, FAR))
            .chain([(0, FAR)])
            .collect()
    };
    assert_eq!(found(&many_in(24)), far_through(0), "25 links in");
    assert_eq!(found(&many_in(25)), [], "26 links in");

    let many_out =
        |count: usize| -> Vec<(usize, usize)> { (8..8 + count).map(|to| (0, to)).collect() };
    assert_eq!(found(&many_out(50)).len(), 3, "50 links out");
    assert_eq!(found(&many_out(51)), [], "51 links out");
}

fn sixth_result() -> usize {
    let (hits, _) = search(&asking(linked(&[]).pack));
    let mut docs: Vec<&str> = hits.iter().map(|h| h.doc_id.as_str()).collect();
    let mut seen = std::collections::HashSet::new();
    docs.retain(|doc| seen.insert(*doc));
    assert!(docs.len() >= 6, "{docs:?}");
    docs[5][3..].parse().unwrap()
}

#[test]
fn only_the_first_five_results_are_followed() {
    assert_eq!(found(&[(4, FAR)]), far_through(4));
    assert_eq!(found(&[(sixth_result(), FAR)]), []);
}

#[test]
fn an_index_page_among_the_results_gives_its_place_to_the_next_one() {
    let sixth = sixth_result();
    let mut links: Vec<(usize, usize)> = (8..59).map(|to| (0, to)).collect();
    links.push((sixth, FAR));
    assert_eq!(found(&links), far_through(sixth));
}

#[test]
fn an_index_without_embeddings_returns_no_linked_notes() {
    let c = linked(&[(0, FAR)]);
    let rows = rows_of(&sixty_documents())
        .into_iter()
        .map(|(record, _)| (record, Vec::new()))
        .collect();
    let graph = std::fs::read(
        c._dir
            .path()
            .join(rhebok::shared::infrastructure::pack::graph::GRAPH_FILE),
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    build(dir.path(), rows);
    std::fs::write(
        dir.path()
            .join(rhebok::shared::infrastructure::pack::graph::GRAPH_FILE),
        graph,
    )
    .unwrap();
    let r = asking(Pack::open(dir.path(), "fake@4", 4).unwrap());
    let (hits, report) = r
        .search_gated_with_report("record body", &Profile::tier(1), 0.0)
        .unwrap();
    assert!(!hits.is_empty());
    assert!(r.connected_notes(&hits, &report).unwrap().is_empty());
}

#[test]
fn a_search_without_results_never_blames_the_links() {
    let r = asking(without_links().pack);
    assert!(r
        .connected_notes(&[], &Default::default())
        .unwrap()
        .is_empty());
}

#[test]
fn a_linked_note_outside_the_project_is_not_returned() {
    let c = linked(&[(0, FAR)]);
    let rows = [0, 1].map(|ord| c.pack.row_of(&chunk(FAR, ord)).unwrap());
    let r = configured(c.pack)
        .excluding_rows(&rows.into())
        .build()
        .unwrap();
    assert!(search(&r).1.unwrap().is_empty());
}

#[test]
fn a_memory_or_mounted_hit_is_never_followed() {
    let elsewhere = tempfile::tempdir().unwrap();
    build(elsewhere.path(), rows_of(&[(7, 0, 1.0)]));
    let open = || Pack::open(elsewhere.path(), "fake@4", 4).unwrap();
    let chunks: Vec<_> = sixty_documents()
        .into_iter()
        .map(|(n, ord, c)| (n, ord, if n == 7 { -0.9 } else { c }))
        .collect();
    let main = || configured(publish(&chunks, &[(7, FAR)]).pack);

    let mounted = main()
        .with_mounts(vec![("theirs".into(), Arc::new(open()))])
        .build()
        .unwrap();
    let (hits, connected) = search(&mounted);
    assert!(hits.iter().any(|h| h.mount.is_some()));
    assert!(connected.unwrap().is_empty());

    let memories = tempfile::tempdir().unwrap();
    let mut rows = rows_of(&[(7, 0, 1.0)]);
    rows[0].0.memory = Some(rhebok::contexts::memory::MemoryFacts {
        kind: rhebok::contexts::memory::MemoryKind::Lesson,
        created: 0,
        origin: rhebok::contexts::memory::Origin::User,
        confidence: 100,
        project: None,
        session: None,
        source_hash: None,
        source_stamp: None,
    });
    build(memories.path(), rows);
    let remembering = main()
        .with_memory(
            Ok(Some(Pack::open(memories.path(), "fake@4", 4).unwrap())),
            Default::default(),
        )
        .build()
        .unwrap();
    let (hits, connected) = search(&remembering);
    assert!(hits.iter().any(|h| h.memory.is_some()));
    assert!(connected.unwrap().is_empty());
}

fn with_a_damaged_word(c: Linked, word: impl Fn(&[usize; 4]) -> usize) -> Linked {
    const HEADER: usize = 40;
    let path = c
        ._dir
        .path()
        .join(rhebok::shared::infrastructure::pack::graph::GRAPH_FILE);
    let mut bytes = std::fs::read(&path).unwrap();
    let sizes = [8, 12, 16, 20]
        .map(|at| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize);
    let at = HEADER + 4 * word(&sizes);
    bytes[at..at + 4].copy_from_slice(&4_000_000_000u32.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
    let pack = Pack::open(c._dir.path(), "fake@4", 4).unwrap();
    Linked { _dir: c._dir, pack }
}

fn without_links() -> Linked {
    let c = linked(&[(0, FAR)]);
    std::fs::remove_file(
        c._dir
            .path()
            .join(rhebok::shared::infrastructure::pack::graph::GRAPH_FILE),
    )
    .unwrap();
    Linked {
        pack: Pack::open(c._dir.path(), "fake@4", 4).unwrap(),
        _dir: c._dir,
    }
}

#[test]
fn a_damaged_document_number_beside_a_result_does_not_stop_a_search() {
    let c = linked(&[]);
    let beside = c.pack.row_of(&chunk(2, 1)).unwrap();
    let r = asking(with_a_damaged_word(c, |_| beside).pack);
    let mut profile = Profile::tier(3);
    profile.budget_ms = 0;
    profile.rerank = None;
    let (hits, report) = r
        .search_gated_with_report("pooling rollout", &profile, 0.0)
        .unwrap();
    assert!(!hits.is_empty());
    assert!(report.stages_run.contains(&"graph"));
}

#[test]
fn missing_or_damaged_links_are_an_error_that_leaves_the_results_alone() {
    let healthy = search(&asking(linked(&[(0, FAR)]).pack)).0;
    let bad_link = with_a_damaged_word(linked(&[(0, FAR)]), |[rows, documents, adjacent, _]| {
        3 * rows + documents + 1 + adjacent + documents + 1
    });
    let bad_document = with_a_damaged_word(linked(&[(0, FAR)]), |_| 0);
    for broken in [without_links(), bad_link, bad_document] {
        let (hits, connected) = search(&asking(broken.pack));
        assert!(connected.is_err());
        assert_eq!(hits.len(), healthy.len());
        assert!(hits
            .iter()
            .zip(&healthy)
            .all(|(a, b)| a.chunk_id == b.chunk_id));
    }
}
