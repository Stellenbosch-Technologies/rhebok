use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::Hash;

use crate::shared::domain::model::Chunk;

pub const FOLLOWED_LINK_KINDS: [&str; 3] = ["wikilink", "link", "superseded-by"];

fn seed_positions(seeds: &[String]) -> HashMap<&str, usize> {
    let mut positions = HashMap::new();
    for (position, seed) in seeds.iter().enumerate() {
        positions.entry(seed.as_str()).or_insert(position);
    }
    positions
}

pub fn adjacent_order(
    found: impl IntoIterator<Item = (String, String, String, i64)>,
    seeds: &[String],
) -> Vec<String> {
    let positions = seed_positions(seeds);
    let ordered: BTreeSet<(usize, String, i64, String)> = found
        .into_iter()
        .filter(|(_, id, _, _)| !positions.contains_key(id.as_str()))
        .filter_map(|(seed, id, doc, ord)| Some((*positions.get(seed.as_str())?, doc, ord, id)))
        .collect();
    let mut seen = HashSet::new();
    ordered
        .into_iter()
        .map(|(_, _, _, id)| id)
        .filter(|id| seen.insert(id.clone()))
        .collect()
}

pub fn linked_order(
    found: impl IntoIterator<Item = (String, String)>,
    seeds: &[String],
) -> Vec<String> {
    let positions = seed_positions(seeds);
    let ordered: BTreeSet<(usize, String)> = found
        .into_iter()
        .filter_map(|(seed, doc)| Some((*positions.get(seed.as_str())?, doc)))
        .collect();
    let mut seen = HashSet::new();
    ordered
        .into_iter()
        .map(|(_, doc)| Chunk::id(&doc, 0))
        .filter(|id| !positions.contains_key(id.as_str()) && seen.insert(id.clone()))
        .collect()
}

pub fn interleave<T: Clone + Eq + Hash>(arms: &[&[T]], max_neighbors: usize) -> Vec<T> {
    let mut seen = HashSet::new();
    let mut chosen = Vec::with_capacity(max_neighbors);
    let mut turns: Vec<_> = arms
        .iter()
        .map(|arm| arm.iter().take(max_neighbors))
        .collect();
    while chosen.len() < max_neighbors {
        let round: Vec<&T> = turns.iter_mut().filter_map(Iterator::next).collect();
        if round.is_empty() {
            break;
        }
        for id in round {
            if chosen.len() < max_neighbors && seen.insert(id) {
                chosen.push(id.clone());
            }
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn found(rows: &[(&str, &str, i64)]) -> Vec<(String, String, String, i64)> {
        rows.iter()
            .map(|(seed, doc, ord)| {
                (
                    seed.to_string(),
                    format!("{doc}:{ord}"),
                    doc.to_string(),
                    *ord,
                )
            })
            .collect()
    }

    #[test]
    fn adjacent_chunks_order_by_seed_then_document_then_numeric_ordinal() {
        let rows = found(&[
            ("a:4", "a", 3),
            ("b:9", "b", 10),
            ("b:9", "b", 8),
            ("b:9", "b", 9),
            ("b:9", "b", 8),
        ]);
        assert_eq!(
            adjacent_order(rows, &ids(&["b:9", "a:4"])),
            ids(&["b:8", "b:10", "a:3"])
        );
    }

    #[test]
    fn linked_documents_become_their_first_chunk_in_seed_order_without_seeds() {
        let rows = [("b:1", "z"), ("a:1", "c"), ("b:1", "m"), ("b:1", "n")]
            .map(|(seed, doc)| (seed.to_string(), doc.to_string()));
        assert_eq!(
            linked_order(rows, &ids(&["b:1", "a:1", "m:0"])),
            ids(&["n:0", "z:0", "c:0"])
        );
    }

    #[test]
    fn a_neighbour_of_two_seeds_keeps_the_better_position() {
        let seeds = ids(&["a:1", "b:1", "c:1"]);
        let rows = found(&[("c:1", "x", 5), ("b:1", "y", 5), ("a:1", "x", 5)]);
        assert_eq!(adjacent_order(rows, &seeds), ids(&["x:5", "y:5"]));
        let links = [("c:1", "x"), ("b:1", "w"), ("a:1", "x")]
            .map(|(seed, doc)| (seed.to_string(), doc.to_string()));
        assert_eq!(linked_order(links, &seeds), ids(&["x:0", "w:0"]));
    }

    #[test]
    fn interleave_alternates_and_never_reads_past_each_lists_own_limit() {
        let adjacent = ids(&["x", "a1", "a2", "a3"]);
        let linked = ids(&["x", "l1"]);
        assert_eq!(
            interleave(&[&adjacent, &linked], 3),
            ids(&["x", "a1", "l1"])
        );
        assert_eq!(interleave(&[&adjacent, &linked], 2), ids(&["x", "a1"]));
        assert_eq!(
            interleave(&[&ids(&["x", "y", "z"]), &ids(&["x", "y", "w"])], 2),
            ids(&["x", "y"])
        );
    }
}
