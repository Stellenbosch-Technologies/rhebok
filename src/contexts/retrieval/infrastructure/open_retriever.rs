use crate::contexts::embedding::local::LocalEmbedder;
use crate::contexts::embedding::{self, Embedder, CLI_READY_LIMIT};
use crate::contexts::memory;
use crate::contexts::retrieval::rerank::Reranking;
use crate::contexts::retrieval::{needs_query_embed, Retriever, RetrieverBuilder};
use crate::shared::domain::config::{Config, EmbedBackend, Profile, Surface, Weights};
use crate::shared::infrastructure::pack::{self, Pack};
use crate::shared::infrastructure::store::IndexReader;
use anyhow::Result;
use std::sync::Arc;

/// A retriever weighted the way `surface` asked to be weighted, built against
/// that surface's own configured quality tier.
///
/// The surface is not optional, because every caller in here gates its results
/// and the weights multiply the very field the gate reads. A retriever built
/// without knowing which surface will use it is one whose threshold is being
/// compared against a scale nobody configured.
///
/// Equivalent to `retrieve_for_profile(cfg, surface, &cfg.profile_for(surface))`.
/// Callers that search at a profile OTHER than the surface's own default —
/// the dashboard's ad hoc tier override, `rhebok bench`'s sweep across all five
/// tiers on one retriever — must call `retrieve_for_profile` directly with the
/// profile they will actually use, or the store-vs-pack decision below is made
/// against the wrong tier.
pub fn retrieve_for(cfg: &Config, surface: Surface) -> Result<Retriever> {
    retrieve_for_profile(cfg, surface, &cfg.profile_for(surface))
}

/// `retrieve_for`, but the store-vs-pack decision is made against `profile`
/// rather than `surface`'s configured default profile. See `retrieve_for`'s
/// doc comment for when that distinction matters.
pub fn retrieve_for_profile(
    cfg: &Config,
    surface: Surface,
    profile: &Profile,
) -> Result<Retriever> {
    Ok(configured_for_profile(cfg, surface, profile)?.build()?)
}

pub fn configured_for_profile(
    cfg: &Config,
    surface: Surface,
    profile: &Profile,
) -> Result<RetrieverBuilder> {
    let embedder = embedding::for_config(&cfg.embed)?;
    Ok(
        configured_from_disk(cfg, cfg.weights_for(surface), profile, embedder)?
            .with_reranking(Reranking::configured(&cfg.rerank, surface)),
    )
}

pub fn configured_for_prompt_hook(cfg: &Config, profile: &Profile) -> Result<RetrieverBuilder> {
    let embedder = embedding::for_prompt_hook(&cfg.embed)?;
    Ok(
        configured_from_disk(cfg, cfg.weights_for(Surface::Hook), profile, embedder)?
            .with_reranking(Reranking::configured(&cfg.rerank, Surface::Hook)),
    )
}

/// `rhebok search` is ungated, so weights only reorder here and the global
/// `[weights]` table — the one whose whole job is ordering — is the right one.
/// A surface's overrides exist to move its GATE; borrowing them here would make
/// the CLI rank differently from the hook for no reason a user asked for.
pub fn retrieve_for_terminal(cfg: &Config, profile: &Profile) -> Result<Retriever> {
    let embedder = embedding::for_config(&cfg.embed)?;
    Ok(
        configured_from_disk(cfg, cfg.weights.clone(), profile, embedder)?
            .with_reranking(Reranking::configured(&cfg.rerank, Surface::Mcp))
            .build()?,
    )
}

fn configured_from_disk(
    cfg: &Config,
    weights: Weights,
    profile: &Profile,
    embedder: Box<dyn Embedder>,
) -> Result<RetrieverBuilder> {
    let model_id = embedder.model_id();
    // A missing pack is not an error: an index built before packs existed
    // still opens, and the store-backed retriever it gets refuses loudly once
    // a query actually runs. A pack that exists but does not validate IS an
    // error — reported here rather than swallowed, because a stale pack
    // silently attaches correct-looking relevance to the wrong documents. See
    // `pack::open_pack_beside` for the missing-vs-invalid split.
    //
    // Looked up before any decision about the store: this is a filesystem
    // check plus an mmap, not a database connection, so paying for it costs
    // nothing on the path this function exists to make store-free.
    let pack =
        pack::open_pack_beside(&Config::db_path(), &model_id, cfg.embed.dimensions)?.map(Arc::new);
    let memory = memory::open_pack(cfg, &model_id).map(|m| m.map(Arc::new));
    configured_from_opened(cfg, weights, profile, embedder, pack, memory)
}

pub fn configured_from_opened(
    cfg: &Config,
    weights: Weights,
    profile: &Profile,
    embedder: Box<dyn Embedder>,
    pack: Option<Arc<Pack>>,
    memory: Result<Option<Arc<Pack>>>,
) -> Result<RetrieverBuilder> {
    let open_store = || IndexReader::open(&Config::db_path(), cfg.embed.dimensions);
    let retriever = match pack {
        // The store-free path this split exists for: no `Database::new`,
        // no `LOAD EXTENSION`, nothing but the mmap'd pack.
        Some(pack) if !needs_store(profile, &weights, Some(&pack)) => {
            Retriever::packed(pack, embedder)
        }
        // Graph expansion from a pack with no `pack.graph`: the store opens
        // regardless. The pack is still attached
        // when present — vector/bm25/measure read it either way, and the
        // `Database::new` cost is already sunk once `needs_store` is true.
        // `RetrieverBuilder::build` then prefers the STORE's link counts over
        // the pack's, because graph-expanded hits carry no pack row.
        //
        // With no pack at all (an index built before packs existed) the store
        // opens too, and the retriever refuses each query by name.
        pack => Retriever::from_store(open_store()?, embedder).with_pack(pack),
    };
    Ok(retriever
        .with_memory(memory, cfg.memory.clone())
        .with_weights(weights)
        .with_entity_links(cfg.entities.follows_links())
        .with_entity_matches(cfg.entities.matches_query()))
}

// RE-ENABLED, reversing the MEASURED HOLD below, now that the caller
// tells us whether the profile can be served without a store at all.
//
// On the 100-case golden set, same corpus, quiet machine, bench repeatable
// to 0.01, the pack loses recall at every tier where it matters:
//
//     tier         store   pack    latency
//     instant      0.52    0.42    -48%
//     fast (hook)  0.83    0.76    -17%
//     balanced     0.85    0.80    -17%
//     thorough     0.86    0.84    -22%
//     exhaustive   0.87    0.87    -24%
//
// Seven cases in a hundred at the hook's tier, and that recall loss is
// exactly why an earlier change turned the pack back off: stage 1a's own BM25
// still came from lbug, so the store opened anyway and the 110-202ms of
// `Database::new` the pack exists to remove was never actually removed —
// a bad trade of recall for latency nobody collected. Tasks 1-5 of stage
// 1b moved BM25 and the measure stage onto the pack too, and THIS task
// makes the store optional in the first place, so a tier that needs
// neither graph expansion nor authority weighting (tier 1, the hook's
// default) now removes the `Database::new` cost for real. The recall
// table above has not been re-measured since; task 7 re-benches it and
// returns the decision — re-enabling here is necessary for that
// measurement to be possible at all, not a verdict that the trade is now
// good.
//
// The pack is still BUILT on every index run and still validated on open:
// it is what exposed both the stale FTS index and the split relevance
// scale, and a pack that disagrees with its manifest must still refuse
// rather than serve the right score against the wrong document.
//
// Graph expansion is served by the pack when it carries `pack.graph`. A
// pack published before that file existed does not, and only then does
// a tier that expands open the store.
//
// Authority weighting used to be the other half of this condition, and it
// was the expensive half: ANY non-zero `authority` sent EVERY tier down
// the store path, because `inbound_link_counts` lived only in the
// database. Measured on the live index, same binary, five runs each:
// 0.22-0.27s of tier-1 wall clock with `authority = 0.3` against
// 0.10-0.12s with `0.0` — roughly half the prompt latency for a signal
// whose recall effect measured as a wash. The counts are now published in
// `pack.links`, joined by the row ordinal like every other pack file, so
// authority costs nothing here and is a real option again.
//
// A pack must actually be present for that: with none, the counts are
// still store-only, so `authority > 0.0` opens the store exactly as before
// rather than silently dropping the lift.
fn needs_store(profile: &Profile, weights: &Weights, pack: Option<&Pack>) -> bool {
    let graph_in_pack = pack.is_some_and(|pk| pk.has_graph());
    (profile.graph.is_some() && !graph_in_pack) || (weights.authority > 0.0 && pack.is_none())
}

pub fn ready_for_cli(cfg: &Config) -> Result<()> {
    if cfg.embed.backend != EmbedBackend::Local {
        return Ok(());
    }
    let model_id = embedding::for_config(&cfg.embed)?.model_id();
    if !query_will_embed(cfg, &model_id) {
        return Ok(());
    }
    LocalEmbedder::new(&cfg.embed).wait_ready(CLI_READY_LIMIT)
}

fn query_will_embed(cfg: &Config, model_id: &str) -> bool {
    let main = pack::open_pack_beside(&Config::db_path(), model_id, cfg.embed.dimensions)
        .ok()
        .flatten()
        .map(|pack| pack.has_vectors());
    let memory = memory::open_pack(cfg, model_id)
        .ok()
        .flatten()
        .map(|pack| pack.has_vectors());
    needs_query_embed(main, memory)
}
