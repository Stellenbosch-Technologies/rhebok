use crate::contexts::evaluation::domain::first_result::IndexedDocument;
use crate::contexts::evaluation::domain::hubs::NEIGHBOURS;
use crate::shared::infrastructure::pack::scope::RowSet;
use crate::shared::infrastructure::pack::Pack;
use anyhow::Result;
use std::collections::BTreeMap;

pub const ASK_AT_MOST: usize = 5_000;
const SEARCH_EFFORT: usize = 200;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TimesReturned {
    pub asked: usize,
    pub by_row: BTreeMap<usize, u32>,
}

pub fn times_returned(
    pack: &Pack,
    scope: Option<&RowSet>,
    ask_at_most: usize,
) -> Result<Option<TimesReturned>> {
    let everything = RowSet::all(pack.rows());
    let scope = scope.unwrap_or(&everything);
    let rows: Vec<usize> = scope.iter().collect();
    if !pack.has_vectors() || rows.len() <= NEIGHBOURS + 1 {
        return Ok(None);
    }
    let asked = rows.len().min(ask_at_most);
    let mut by_row: BTreeMap<usize, u32> = rows.iter().map(|&row| (row, 0)).collect();
    for i in 0..asked {
        let asking = rows[i * rows.len() / asked];
        let Some(vector) = pack.vector(asking)? else {
            continue;
        };
        pack.nearest_rows(&vector, NEIGHBOURS + 1, SEARCH_EFFORT, scope)?
            .into_iter()
            .map(|(row, _)| row)
            .filter(|&row| row != asking)
            .take(NEIGHBOURS)
            .for_each(|row| *by_row.entry(row).or_default() += 1);
    }
    Ok(Some(TimesReturned { asked, by_row }))
}

pub fn indexed_documents(pack: &Pack, scope: Option<&RowSet>) -> Result<Vec<IndexedDocument>> {
    let mut chunks: BTreeMap<(String, String), usize> = BTreeMap::new();
    for row in (0..pack.rows()).filter(|&row| scope.is_none_or(|s| s.contains(row))) {
        let record = pack.record(row)?;
        *chunks.entry((record.uri, record.source_type)).or_default() += 1;
    }
    Ok(chunks
        .into_iter()
        .map(|((uri, source_type), chunks)| IndexedDocument {
            uri,
            source_type,
            chunks,
        })
        .collect())
}
