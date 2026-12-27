#[derive(Debug, Default, Clone, Copy)]
pub struct IndexStats {
    pub added: usize,
    pub updated: usize,
    pub skipped: usize,
    pub deleted: usize,
    pub chunks: usize,
    /// How much of `chunks` a re-index actually wrote, from `ChunkDelta`
    /// summed across every changed document — the whole point of
    /// `replace_chunks` is that this is usually far smaller than `chunks`.
    pub chunks_written: usize,
    /// Chunks whose row and vector were reused unchanged.
    pub chunks_reused: usize,
    /// Chunks deleted because their text changed or they no longer exist.
    pub chunks_pruned: usize,
    pub chunks_extracted: usize,
}

/// What one `backfill_vectors` call did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BackfillStats {
    /// Chunks embedded and written this call.
    pub embedded: usize,
    /// Chunks still without a vector when this call returned — either the
    /// `budget` ran out, or `IndexLock` was contended and no work happened
    /// at all. `0` means the backlog is fully drained.
    pub remaining: usize,
    /// Whether the pack was rebuilt and republished this call. True when
    /// `remaining` is `0` and either this call embedded something or the
    /// published pack carries fewer vectors than the store, which is what an
    /// earlier call whose republish failed leaves behind. Never on a call
    /// that found the backlog empty and the pack current, which would
    /// otherwise republish on every idle poll.
    pub republished: bool,
}
