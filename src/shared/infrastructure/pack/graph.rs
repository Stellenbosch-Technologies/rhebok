use anyhow::{Context, Result};
use memmap2::Mmap;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use crate::shared::domain::entity_names::normalize;
use crate::shared::domain::expansion::{interleave, FOLLOWED_LINK_KINDS};
use crate::shared::infrastructure::pack::entities::{self, Entity, KeysDigest, DIGEST_BYTES};

pub const GRAPH_FILE: &str = "pack.graph";
pub const LINK_MAX_PERCENT: usize = 5;
pub const LINK_MIN_ELIGIBLE: usize = 2 * 100 / LINK_MAX_PERCENT;

const MAGIC: &[u8; 8] = b"BRNGRPH2";
const MAGIC_V1: &[u8; 8] = b"BRNGRPH1";
const HEADER: usize = 40;
const HEADER_V1: usize = 24;
const NONE: u32 = u32::MAX;

#[derive(Debug, Default)]
pub struct Source {
    pub chunks: Vec<(String, String, i64)>,
    pub documents: Vec<String>,
    pub next_chunk: Vec<(String, String)>,
    pub links: Vec<(String, String, String)>,
    pub mentions: Vec<(String, String, String)>,
    pub eligible_documents: Vec<String>,
}

pub fn write(dir: &Path, row_chunk_ids: &[String], source: &Source) -> Result<()> {
    let row_of: HashMap<&str, u32> = row_chunk_ids
        .iter()
        .enumerate()
        .map(|(row, id)| (id.as_str(), row as u32))
        .collect();
    let documents: BTreeSet<&str> = source
        .documents
        .iter()
        .map(String::as_str)
        .chain(source.chunks.iter().map(|(_, doc, _)| doc.as_str()))
        .collect();
    let doc_of: HashMap<&str, u32> = documents
        .iter()
        .enumerate()
        .map(|(n, doc)| (*doc, n as u32))
        .collect();

    let rows = row_chunk_ids.len();
    let mut row_doc = vec![NONE; rows];
    let mut row_ord = vec![0u32; rows];
    let mut first_row = vec![NONE; documents.len()];
    for (chunk, doc, ord) in &source.chunks {
        let (Some(&row), Some(&d)) = (row_of.get(chunk.as_str()), doc_of.get(doc.as_str())) else {
            continue;
        };
        row_doc[row as usize] = d;
        row_ord[row as usize] = u32::try_from(*ord)
            .with_context(|| format!("pack graph: chunk {chunk} has ord {ord}"))?;
        if *ord == 0 {
            first_row[d as usize] = row;
        }
    }
    if let Some(row) = row_doc.iter().position(|d| *d == NONE) {
        anyhow::bail!(
            "pack graph: row {row} ({}) has no document",
            row_chunk_ids[row]
        );
    }

    let mut adjacent: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); rows];
    for (a, b) in &source.next_chunk {
        if let (Some(&a), Some(&b)) = (row_of.get(a.as_str()), row_of.get(b.as_str())) {
            adjacent[a as usize].insert(b);
            adjacent[b as usize].insert(a);
        }
    }
    let mut linked: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for (from, to, kind) in &source.links {
        if !FOLLOWED_LINK_KINDS.contains(&kind.as_str()) {
            continue;
        }
        if let (Some(&from), Some(&to)) = (doc_of.get(from.as_str()), doc_of.get(to.as_str())) {
            linked.entry(from).or_default().insert(to);
        }
    }
    let links: Vec<BTreeSet<u32>> = (0..documents.len() as u32)
        .map(|d| linked.remove(&d).unwrap_or_default())
        .collect();

    let linkable = linkable_entities(source, &row_of, &row_doc, &doc_of);
    let mut row_entities: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); rows];
    for (e, (_, entity_rows)) in linkable.iter().enumerate() {
        for &row in entity_rows {
            row_entities[row as usize].insert(e as u32);
        }
    }
    let (entities, entity_rows): (Vec<Entity>, Vec<BTreeSet<u32>>) = linkable.into_iter().unzip();

    let adjacent_total: usize = adjacent.iter().map(BTreeSet::len).sum();
    let links_total: usize = links.iter().map(BTreeSet::len).sum();
    let pairs: usize = entity_rows.iter().map(BTreeSet::len).sum();
    let digest = entities::keys_digest(entities.iter().map(|e| e.key.as_str()));
    let mut words: Vec<u32> = Vec::with_capacity(
        4 * rows
            + 2 * documents.len()
            + adjacent_total
            + links_total
            + entities.len()
            + 2 * pairs
            + 4,
    );
    words.extend(&row_doc);
    words.extend(&row_ord);
    words.extend(&first_row);
    push_lists(&mut words, &adjacent)?;
    push_lists(&mut words, &links)?;
    push_lists(&mut words, &row_entities)?;
    push_lists(&mut words, &entity_rows)?;

    let p = dir.join(GRAPH_FILE);
    crate::shared::infrastructure::pack::write_buffered(&p, |out| {
        use std::io::Write;
        out.write_all(MAGIC)?;
        for n in [
            rows,
            documents.len(),
            adjacent_total,
            links_total,
            entities.len(),
            pairs,
        ] {
            out.write_all(&(n as u32).to_le_bytes())?;
        }
        out.write_all(&digest)?;
        for w in &words {
            out.write_all(&w.to_le_bytes())?;
        }
        Ok(())
    })?;
    entities::write(dir, rows, &entities)
}

#[derive(Default)]
struct Mentioned<'a> {
    rows: BTreeSet<u32>,
    docs: BTreeSet<u32>,
    names: BTreeMap<&'a str, usize>,
    kinds: BTreeMap<&'a str, usize>,
}

fn linkable_entities(
    source: &Source,
    row_of: &HashMap<&str, u32>,
    row_doc: &[u32],
    doc_of: &HashMap<&str, u32>,
) -> Vec<(Entity, BTreeSet<u32>)> {
    let eligible: HashSet<u32> = source
        .eligible_documents
        .iter()
        .filter_map(|doc| doc_of.get(doc.as_str()).copied())
        .collect();
    let eligible_with_rows: HashSet<u32> = row_doc
        .iter()
        .copied()
        .filter(|d| eligible.contains(d))
        .collect();
    let eligible_total = eligible_with_rows.len();

    let mut mentioned: BTreeMap<String, Mentioned> = BTreeMap::new();
    for (chunk, name, kind) in &source.mentions {
        let Some(&row) = row_of.get(chunk.as_str()) else {
            continue;
        };
        let key = normalize(name);
        if key.is_empty() {
            continue;
        }
        let m = mentioned.entry(key).or_default();
        m.rows.insert(row);
        m.docs.insert(row_doc[row as usize]);
        *m.names.entry(name).or_default() += 1;
        *m.kinds.entry(kind).or_default() += 1;
    }
    mentioned
        .into_iter()
        .filter(|(_, m)| {
            m.docs.len() >= 2 && m.docs.len() * 100 <= LINK_MAX_PERCENT * eligible_total
        })
        .map(|(key, m)| {
            let entity = Entity {
                key,
                name: most_frequent(&m.names),
                kind: most_frequent(&m.kinds),
                documents: m.docs.len() as u32,
            };
            (entity, m.rows)
        })
        .collect()
}

fn most_frequent(counts: &BTreeMap<&str, usize>) -> String {
    counts
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(s, _)| s.to_string())
        .unwrap_or_default()
}

fn push_lists(words: &mut Vec<u32>, lists: &[BTreeSet<u32>]) -> Result<()> {
    let mut offset = 0u32;
    words.push(0);
    for list in lists {
        offset = offset
            .checked_add(list.len() as u32)
            .context("pack graph: too many edges for a u32 offset")?;
        words.push(offset);
    }
    for list in lists {
        words.extend(list);
    }
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct DocumentLinks {
    pub to: Vec<u32>,
    pub from: Vec<u32>,
}

impl DocumentLinks {
    pub fn is_index_page(&self) -> bool {
        self.to.len() > 50 || self.from.len() > 25
    }
}

pub struct Reader {
    map: Mmap,
    header: usize,
    rows: usize,
    docs: usize,
    adjacent: usize,
    entity_arm: Option<EntityArm>,
    #[cfg(test)]
    reads: std::sync::atomic::AtomicUsize,
}

struct EntityArm {
    start: usize,
    entities: usize,
    pairs: usize,
    digest: KeysDigest,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("graph::Reader")
            .field("rows", &self.rows)
            .field("docs", &self.docs)
            .finish()
    }
}

impl Reader {
    pub fn open(dir: &Path, rows: usize) -> Result<Option<Reader>> {
        let p = dir.join(GRAPH_FILE);
        let f = match std::fs::File::open(&p) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("open {}", p.display())),
        };
        let map = unsafe { Mmap::map(&f) }.context("mmap pack.graph")?;
        let header = match map.get(0..8) {
            Some(magic) if magic == MAGIC && map.len() >= HEADER => HEADER,
            Some(magic) if magic == MAGIC_V1 && map.len() >= HEADER_V1 => HEADER_V1,
            _ => anyhow::bail!("{} is not a pack.graph file", p.display()),
        };
        let field = |i: usize| u32::from_le_bytes(map[8 + 4 * i..12 + 4 * i].try_into().unwrap());
        let (declared, docs, adjacent, links) = (
            field(0) as usize,
            field(1) as usize,
            field(2) as usize,
            field(3) as usize,
        );
        let start = 3 * declared + 2 * docs + adjacent + links + 2;
        let entity_arm = (header == HEADER).then(|| {
            let mut digest = [0u8; DIGEST_BYTES];
            digest.copy_from_slice(&map[HEADER - DIGEST_BYTES..HEADER]);
            EntityArm {
                start,
                entities: field(4) as usize,
                pairs: field(5) as usize,
                digest,
            }
        });
        let words = start
            + entity_arm
                .as_ref()
                .map_or(0, |arm| declared + arm.entities + 2 * arm.pairs + 2);
        anyhow::ensure!(
            declared == rows && map.len() == header + 4 * words,
            "{} declares {declared} rows in {} bytes against the records' {rows} rows — \
             a stale graph would join one chunk's neighbours to another",
            p.display(),
            map.len()
        );
        Ok(Some(Reader {
            map,
            header,
            rows,
            docs,
            adjacent,
            entity_arm,
            #[cfg(test)]
            reads: Default::default(),
        }))
    }

    fn word(&self, i: usize) -> Result<u32> {
        #[cfg(test)]
        self.reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let o = self.header + 4 * i;
        let bytes = self
            .map
            .get(o..o + 4)
            .context("pack.graph read past its end")?;
        Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
    }

    pub fn doc_of(&self, row: u32) -> Result<u32> {
        anyhow::ensure!((row as usize) < self.rows, "pack.graph has no row {row}");
        self.word(row as usize)
    }

    pub fn document_links(&self) -> Result<Vec<DocumentLinks>> {
        let mut all = vec![DocumentLinks::default(); self.docs];
        for doc in 0..self.docs as u32 {
            for target in self.links(doc)? {
                all[doc as usize].to.push(target);
                all[target as usize].from.push(doc);
            }
        }
        Ok(all)
    }

    fn ord_of(&self, row: u32) -> Result<u32> {
        self.word(self.rows + row as usize)
    }

    fn first_row(&self, doc: u32) -> Result<Option<u32>> {
        anyhow::ensure!(
            (doc as usize) < self.docs,
            "pack.graph has no document {doc}"
        );
        let row = self.word(2 * self.rows + doc as usize)?;
        Ok((row != NONE).then_some(row))
    }

    fn list(
        &self,
        offsets: usize,
        values: usize,
        count: usize,
        i: u32,
        limit: usize,
    ) -> Result<Vec<u32>> {
        self.span(offsets, count, i)?
            .map(|k| self.value(values, k, limit))
            .collect()
    }

    fn span(&self, offsets: usize, count: usize, i: u32) -> Result<std::ops::Range<usize>> {
        anyhow::ensure!((i as usize) < count, "pack.graph list {i} is out of range");
        let (start, end) = (
            self.word(offsets + i as usize)? as usize,
            self.word(offsets + i as usize + 1)? as usize,
        );
        anyhow::ensure!(start <= end, "pack.graph offsets run backwards at {i}");
        Ok(start..end)
    }

    fn value(&self, values: usize, k: usize, limit: usize) -> Result<u32> {
        let v = self.word(values + k)?;
        anyhow::ensure!(
            (v as usize) < limit,
            "pack.graph edge to {v} is out of range"
        );
        Ok(v)
    }

    fn adjacent(&self, row: u32) -> Result<Vec<u32>> {
        let offsets = 2 * self.rows + self.docs;
        self.list(offsets, offsets + self.rows + 1, self.rows, row, self.rows)
    }

    fn links(&self, doc: u32) -> Result<Vec<u32>> {
        let offsets = 3 * self.rows + self.docs + 1 + self.adjacent;
        self.list(offsets, offsets + self.docs + 1, self.docs, doc, self.docs)
    }

    pub fn entity_count(&self) -> usize {
        self.entity_arm.as_ref().map_or(0, |arm| arm.entities)
    }

    pub fn has_entity_arm(&self) -> bool {
        self.entity_arm.is_some()
    }

    pub fn rows_with_entity(&self) -> Result<usize> {
        let Some(arm) = &self.entity_arm else {
            return Ok(0);
        };
        let mut counted = 0;
        let mut before = self.word(arm.start)?;
        for row in 0..self.rows {
            let after = self.word(arm.start + row + 1)?;
            counted += usize::from(after > before);
            before = after;
        }
        Ok(counted)
    }

    pub fn entity_digest(&self) -> Option<KeysDigest> {
        self.entity_arm.as_ref().map(|arm| arm.digest)
    }

    pub fn entities_of(&self, row: u32) -> Result<Vec<u32>> {
        anyhow::ensure!((row as usize) < self.rows, "pack.graph has no row {row}");
        let Some(arm) = &self.entity_arm else {
            return Ok(Vec::new());
        };
        self.list(
            arm.start,
            arm.start + self.rows + 1,
            self.rows,
            row,
            arm.entities,
        )
    }

    pub fn entity_row_count(&self, entity: u32) -> Result<usize> {
        Ok(self.entity_rows(entity)?.1.len())
    }

    pub fn rows_of_entity(&self, entity: u32) -> Result<Vec<u32>> {
        let (values, span) = self.entity_rows(entity)?;
        span.map(|k| self.value(values, k, self.rows)).collect()
    }

    fn entity_rows(&self, entity: u32) -> Result<(usize, std::ops::Range<usize>)> {
        let arm = self
            .entity_arm
            .as_ref()
            .with_context(|| format!("pack.graph has no entity {entity}: it predates entities"))?;
        let offsets = arm.start + self.rows + 1 + arm.pairs;
        let values = offsets + arm.entities + 1;
        Ok((values, self.span(offsets, arm.entities, entity)?))
    }

    pub fn expand(
        &self,
        seeds: &[u32],
        hops: u8,
        max_neighbors: usize,
        follow_entities: bool,
    ) -> Result<Vec<u32>> {
        if seeds.is_empty() || max_neighbors == 0 {
            return Ok(Vec::new());
        }
        let depth = hops.max(1);
        let seed_set: HashSet<u32> = seeds.iter().copied().collect();

        let mut adjacent = Vec::new();
        let mut linked = Vec::new();
        let mut adjacent_seen = seed_set.clone();
        let mut linked_seen = HashSet::new();
        for &seed in seeds {
            let mut near = Vec::new();
            for row in walk(seed, depth, |row| self.adjacent(row))? {
                if adjacent_seen.insert(row) {
                    near.push((self.doc_of(row)?, self.ord_of(row)?, row));
                }
            }
            near.sort_unstable();
            adjacent.extend(near.into_iter().map(|(_, _, row)| row));

            let mut docs: Vec<u32> = walk(self.doc_of(seed)?, depth, |doc| self.links(doc))?
                .into_iter()
                .filter(|doc| linked_seen.insert(*doc))
                .collect();
            docs.sort_unstable();
            for doc in docs {
                if let Some(row) = self.first_row(doc)? {
                    if !seed_set.contains(&row) {
                        linked.push(row);
                    }
                }
            }
        }

        if !follow_entities {
            return Ok(interleave(&[&adjacent, &linked], max_neighbors));
        }
        let entity = self.entity_neighbours(seeds, &seed_set, max_neighbors)?;
        Ok(interleave(&[&adjacent, &linked, &entity], max_neighbors))
    }

    fn entity_neighbours(
        &self,
        seeds: &[u32],
        seed_set: &HashSet<u32>,
        limit: usize,
    ) -> Result<Vec<u32>> {
        let mut followed = BTreeSet::new();
        for &row in seeds {
            followed.extend(self.entities_of(row)?);
        }
        let mut rarest_first = Vec::with_capacity(followed.len());
        for entity in followed {
            rarest_first.push((self.entity_row_count(entity)?, entity));
        }
        rarest_first.sort_unstable();

        let mut taken = HashSet::new();
        let mut neighbours = Vec::new();
        for (_, entity) in rarest_first {
            let (values, span) = self.entity_rows(entity)?;
            for k in span {
                if neighbours.len() >= limit {
                    return Ok(neighbours);
                }
                let row = self.value(values, k, self.rows)?;
                if !seed_set.contains(&row) && taken.insert(row) {
                    neighbours.push(row);
                }
            }
        }
        Ok(neighbours)
    }
}

fn walk(start: u32, depth: u8, next: impl Fn(u32) -> Result<Vec<u32>>) -> Result<HashSet<u32>> {
    let mut frontier = HashSet::from([start]);
    let mut reached = HashSet::new();
    for _ in 0..depth {
        let mut step = HashSet::new();
        for node in &frontier {
            step.extend(next(*node)?);
        }
        reached.extend(step.iter().copied());
        frontier = step;
    }
    Ok(reached)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    const CROWD: usize = 300;

    fn crowded(dir: &Path) -> Reader {
        let mut ids = vec!["seed:0".to_string()];
        let mut chunks = vec![("seed:0".to_string(), "seed".to_string(), 0)];
        let mut mentions = vec![(
            "seed:0".to_string(),
            "Crowd Name".to_string(),
            "person".to_string(),
        )];
        for ord in 0..CROWD {
            let id = format!("crowd:{ord}");
            ids.push(id.clone());
            chunks.push((id.clone(), "crowd".to_string(), ord as i64));
            mentions.push((id, "Crowd Name".to_string(), "person".to_string()));
        }
        for d in 0..40 {
            let id = format!("filler{d:02}:0");
            ids.push(id.clone());
            chunks.push((id, format!("filler{d:02}"), 0));
        }
        let documents: Vec<String> = chunks.iter().map(|(_, doc, _)| doc.clone()).collect();
        let source = Source {
            chunks,
            documents: documents.clone(),
            eligible_documents: documents,
            mentions,
            ..Default::default()
        };
        write(dir, &ids, &source).unwrap();
        Reader::open(dir, ids.len()).unwrap().unwrap()
    }

    fn words_read_by_one_expansion(reader: &Reader, max_neighbors: usize) -> usize {
        reader.reads.store(0, Ordering::Relaxed);
        let got = reader.expand(&[0], 1, max_neighbors, true).unwrap();
        assert_eq!(got.len(), max_neighbors.min(CROWD));
        reader.reads.load(Ordering::Relaxed)
    }

    #[test]
    fn a_crowded_entity_is_read_only_as_far_as_the_cap_needs() {
        let dir = tempfile::tempdir().unwrap();
        let reader = crowded(dir.path());
        assert_eq!(reader.entity_count(), 1);
        assert_eq!(reader.entity_row_count(0).unwrap(), CROWD + 1);

        let small = words_read_by_one_expansion(&reader, 2);
        let large = words_read_by_one_expansion(&reader, CROWD);
        assert!(
            small < 40,
            "a cap of 2 read {small} words of pack.graph; the entity has {} rows",
            CROWD + 1
        );
        assert!(
            large > CROWD,
            "the control must read the whole entity: {large} words"
        );
    }
}
