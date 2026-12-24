use crate::shared::domain::config::{MemoryConfig, Weights};
use crate::shared::domain::hit::Hit;
use crate::shared::domain::lifecycle::Lifecycle;
use crate::shared::domain::memory_facts::MemoryKind;
use std::collections::HashMap;

/// Where a hit's lifecycle comes from, and it is NOT always the hit itself.
///
/// `Hit.lifecycle` is filled by `Pack::hydrate` from `pack.status` using the row
/// ordinal. A GRAPH-EXPANDED hit has no pack row — `IndexReader::expand` builds it
/// straight from the database — so it arrives `Current` no matter what its
/// document declares. Without this, a superseded record pulled in by expansion
/// is injected undemoted.
///
/// STILL NEEDED after `expand` gained a kind filter, and the reason is easy to
/// get wrong. That filter stops expansion following the `supersedes` tombstone
/// pointer, but it deliberately KEEPS `wikilink` and `superseded-by` — so a
/// superseded document reached by an ordinary prose link still enters the pool,
/// and this is the only thing that demotes it. Deleting either one leaves a
/// retired record reaching a prompt at full weight.
///
/// Mirrors `Authority` deliberately, for the same reason and with the same
/// shape: the store's map is keyed by DOCUMENT and therefore covers hits with
/// no row, while the pack's per-row bytes cover everything a storeless
/// retriever can produce.
pub enum LifecycleSource {
    /// No store open. Every hit came from the pack and already carries its own
    /// byte, so `Hit.lifecycle` is the whole answer.
    Row,
    /// A store is open (tiers 2-4, or authority weighting). Keyed by document,
    /// so it reaches graph-expanded hits. Absent from the map means `Current` —
    /// `all_lifecycles` omits those to keep it small.
    Store(HashMap<String, Lifecycle>),
}

/// Where a hit's inbound link count is read from.
///
/// Two backends fill one role, so they are named rather than blended: a hit
/// must be lifted by exactly one of them, and which one is decided once, at
/// construction, rather than per hit. `pack_link_counts_match_the_store`
/// (tests/it/retrieve_primitives.rs) is what pins the two to the same numbers.
pub enum Authority {
    /// Authority weighting is off (`[weights] authority = 0.0`), or neither
    /// backend could supply counts. `authority_lift(0, 0)` is exactly 1.0, so
    /// this multiplies nothing.
    Off,
    /// Counts read from the store's `LINKS_TO` edges, keyed by document id,
    /// plus the largest of them. Preferred whenever a store is open, because
    /// it also covers graph-expanded hits, which have no pack row.
    Store(HashMap<String, u32>, u32),
    /// The pack path. Each hit already carries its own count on `Hit.inbound`,
    /// joined to its row ordinal when the pack hydrated it, so only the corpus
    /// maximum — `authority_lift`'s denominator — is needed globally.
    Pack(u32),
}

pub struct Ranking {
    pub weights: Weights,
    pub lifecycles: LifecycleSource,
    pub authority: Authority,
    pub memory: MemoryConfig,
    pub now_secs: i64,
}

impl Ranking {
    /// Combined ranking multiplier: source authority times link authority.
    ///
    /// The arithmetic is `Weights::authority_lift`'s and is unchanged by the
    /// pack; only where `(inbound, max)` comes from moved. Every branch that
    /// cannot supply a count yields `(0, 0)`, and `authority_lift(0, 0)` is
    /// exactly 1.0 — being unlinked has never been a demotion and must not
    /// become one.
    pub fn weight_of(&self, hit: &Hit) -> f32 {
        let (inbound, max) = match &self.authority {
            Authority::Off => (0, 0),
            Authority::Store(counts, max) => (counts.get(&hit.doc_id).copied().unwrap_or(0), *max),
            Authority::Pack(max) => (hit.inbound, *max),
        };
        // The store's map wins when it has an entry, because it is keyed by
        // DOCUMENT and therefore covers graph-expanded hits, whose
        // `Hit.lifecycle` is `Current` by construction (no pack row to join).
        // Absent from the map means genuinely `Current`, so falling back to
        // the row's own byte is correct rather than merely convenient.
        let lifecycle = match &self.lifecycles {
            LifecycleSource::Row => hit.lifecycle,
            LifecycleSource::Store(map) => map.get(&hit.doc_id).copied().unwrap_or(hit.lifecycle),
        };
        self.weights.for_source(&hit.source_type)
            * self.weights.authority_lift(inbound, max)
            * self.weights.lifecycle_weight(lifecycle)
            * self
                .weights
                .decay_weight(&hit.source_type, hit.last_used, self.now_secs)
            * self.memory_decay(hit)
    }

    fn memory_decay(&self, hit: &Hit) -> f32 {
        match &hit.memory {
            Some(f) if f.kind == MemoryKind::Episode => {
                let age_days = (self.now_secs - f.created).max(0) as f32 / 86_400.0;
                self.memory.episode_decay(age_days)
            }
            _ => 1.0,
        }
    }

    pub fn weight_and_order(&self, hits: &mut [Hit]) {
        for h in hits.iter_mut() {
            h.relevance = h.relevance.weighted_by(self.weight_of(h));
        }
        hits.sort_by(|a, b| {
            a.relevance
                .strongest_first(b.relevance)
                .then_with(|| a.score.strongest_first(b.score))
                .then_with(|| a.chunk_id.cmp(&b.chunk_id))
        });
    }
}

pub fn boosted(relevance: f32, strength: f32, share: f32) -> f32 {
    if relevance > 0.0 {
        (relevance + (1.0 - relevance) * strength * share).clamp(0.0, 1.0)
    } else {
        relevance
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boosted_lifts_toward_one_by_strength_times_share() {
        assert!((boosted(0.80, 0.5, 1.0) - 0.90).abs() < 1e-6);
        assert!((boosted(0.835, 0.5, 0.0) - 0.835).abs() < 1e-6);
        assert!(boosted(0.99, 1.0, 1.0) <= 1.0);
    }

    #[test]
    fn a_full_lift_of_a_high_relevance_never_passes_one() {
        assert!(boosted(0.8, 1.5, 1.0) <= 1.0);
    }

    #[test]
    fn an_unmeasured_relevance_is_never_lifted() {
        assert_eq!(boosted(0.0, 1.0, 1.0), 0.0);
    }
}
